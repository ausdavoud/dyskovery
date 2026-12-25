//! The window: chrome, pie, list of items and keyboard.

use std::{
    path::PathBuf,
    sync::{Arc, atomic::Ordering::Relaxed},
    time::{Duration, Instant},
};

use gpui::{
    Animation, AnimationExt, AnyElement, App, ClickEvent, Context, CursorStyle, Decorations, Div,
    FocusHandle, Focusable, FontFeatures, FontWeight, Hsla, IntoElement, MouseButton,
    MouseMoveEvent, PathPromptOptions, Pixels, Point, Render, ResizeEdge, ScrollStrategy,
    SharedString, Stateful, Task, UniformListScrollHandle, Window, actions, canvas, div,
    ease_out_quint, prelude::*, px, relative, svg, uniform_list,
};

use crate::{
    pie::{self, Caption, Jump, Pie, Slice},
    scan::{self, Kind, Node, Progress, Volume},
    theme::Theme,
};

actions!(
    dyskovery,
    [
        Back, Enter, Next, Previous, Rescan, OpenFolder, Reveal, Quit
    ]
);

const LIST_WIDTH: Pixels = px(348.0);
const ROW_HEIGHT: Pixels = px(48.0);

enum State {
    Start,
    Scanning {
        progress: Arc<Progress>,
        started: Instant,
        _tasks: [Task<()>; 2],
    },
    Ready {
        tree: Node,
        took: Duration,
        denied: u64,
    },
    Failed(SharedString),
}

pub struct Dyskovery {
    state: State,
    folder: PathBuf,
    /// Child indices from the scanned folder to the open one.
    path: Vec<usize>,
    pie: Pie,
    theme: Theme,
    volumes: Vec<Volume>,
    list: UniformListScrollHandle,
    focus: FocusHandle,
    last_frame: Instant,
    /// Where the mouse went down on the pie, where it is now, and whether it has moved.
    drag: Option<(Point<Pixels>, bool)>,
    /// Changes with every folder opened, which restarts the list's entrance.
    visit: usize,
}

impl Focusable for Dyskovery {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Dyskovery {
    pub fn new(folder: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe_window_appearance(window, |this, window, cx| {
            this.theme = Theme::of(window.appearance());
            if let State::Ready { tree, .. } = &this.state {
                let slices = pie::layout(open_folder(tree, &this.path), &this.theme);
                this.pie.go(slices, None);
            }
            cx.notify();
        })
        .detach();
        let mut this = Self {
            state: State::Start,
            folder: PathBuf::new(),
            path: Vec::new(),
            pie: Pie::new(),
            theme: Theme::of(window.appearance()),
            volumes: scan::volumes(),
            list: UniformListScrollHandle::new(),
            focus: cx.focus_handle(),
            last_frame: Instant::now(),
            drag: None,
            visit: 0,
        };
        if let Some(folder) = folder {
            this.scan(folder, cx);
        }
        this
    }

    /// The folder on screen.
    fn open(&self) -> Option<&Node> {
        match &self.state {
            State::Ready { tree, .. } => Some(open_folder(tree, &self.path)),
            _ => None,
        }
    }

    fn scan(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        self.close();
        self.folder = folder.clone();
        let started = Instant::now();
        let progress = Arc::new(Progress::default());
        let work = cx.background_spawn({
            let progress = progress.clone();
            async move { scan::scan(&folder, &progress) }
        });
        let finish = cx.spawn(async move |this, cx| {
            let result = work.await;
            this.update(cx, |this, cx| this.finish(result, started.elapsed(), cx))
                .ok();
        });
        let tick = cx.spawn(async move |this, cx| {
            while this.update(cx, |this, cx| this.show_progress(cx)).is_ok() {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
            }
        });
        self.state = State::Scanning {
            progress,
            started,
            _tasks: [finish, tick],
        };
        cx.notify();
    }

    /// Stops a running scan and forgets the current one.
    fn close(&mut self) {
        if let State::Scanning { progress, .. } = &self.state {
            progress.cancel.store(true, Relaxed);
        }
        self.state = State::Start;
        self.path.clear();
        self.pie.clear();
        self.pie.face_front();
    }

    /// The subfolders found so far, largest first, with their position in `Progress::top`.
    fn found(progress: &Progress) -> Vec<(usize, SharedString, u64)> {
        let mut found: Vec<_> = progress
            .top
            .get()
            .into_iter()
            .flatten()
            .enumerate()
            .map(|(i, (name, size))| {
                (
                    i,
                    name.to_string_lossy().into_owned().into(),
                    size.load(Relaxed),
                )
            })
            .filter(|(_, _, size)| *size > 0)
            .collect();
        found.sort_by_key(|(_, _, size)| std::cmp::Reverse(*size));
        found
    }

    /// Grows the pie while the scan runs. It stays grey until sizes are final.
    fn show_progress(&mut self, cx: &mut Context<Self>) {
        let State::Scanning { progress, .. } = &self.state else {
            return;
        };
        let mut found = Self::found(progress);
        let total = found.iter().map(|(_, _, size)| size).sum::<u64>().max(1) as f32;
        // Keep each slice in its place in the circle; only its size changes.
        found.sort_by_key(|(index, ..)| *index);
        let mut slices = vec![pie::hub(HUB_KEY, &self.theme)];
        let mut start = 0.0;
        for (index, label, size) in found {
            let share = size as f32 / total;
            slices.push(Slice {
                key: index + 1,
                parent: HUB_KEY,
                rel: Vec::new(),
                label,
                size,
                ring: 1,
                start,
                end: start + share,
                height: pie::height(share),
                color: self.theme.other,
            });
            start += share;
        }
        self.pie.go(slices, None);
        cx.notify();
    }

    fn finish(&mut self, result: std::io::Result<Node>, took: Duration, cx: &mut Context<Self>) {
        let State::Scanning { progress, .. } = &self.state else {
            return;
        };
        let progress = progress.clone();
        let tree = match result {
            Ok(tree) => tree,
            Err(error) => {
                let folder = self.folder.display();
                let message = format!("{folder} can't be read: {error}");
                self.close();
                self.state = State::Failed(message.into());
                cx.notify();
                return;
            }
        };
        // Grey slices from the scan become the coloured ones of the finished pie.
        self.pie.rekey(|key| {
            if key == HUB_KEY {
                return Some(pie::key(&tree));
            }
            let (name, _) = progress.top.get()?.get(key.checked_sub(1)?)?;
            tree.children
                .iter()
                .find(|child| *child.name == **name)
                .map(pie::key)
        });
        let denied = progress.denied.load(Relaxed);
        self.state = State::Ready { tree, took, denied };
        self.pie.face_front();
        self.show(None, cx);
    }

    /// Flies the pie to the open folder.
    fn show(&mut self, jump: Option<Jump>, cx: &mut Context<Self>) {
        // The outer ring shows what is inside the largest items.
        let items = self.open().map_or(0, |dir| dir.children.len());
        for index in 0..items.min(self.theme.slices.len()) {
            self.fill(&[&self.path[..], &[index]].concat());
        }
        let Some(slices) = self.open().map(|dir| pie::layout(dir, &self.theme)) else {
            return;
        };
        self.pie.go(slices, jump);
        self.list.scroll_to_item(0, ScrollStrategy::Top);
        self.visit += 1;
        cx.notify();
    }

    /// Lists the folder at `path` if the scan kept only its totals. Such folders are small enough
    /// to do this between two frames.
    fn fill(&mut self, path: &[usize]) {
        let place = self.path_of(path);
        if let State::Ready { tree, .. } = &mut self.state
            && open_folder(tree, path).collapsed()
            && let Ok(fresh) = scan::scan(&place, &Progress::default())
        {
            tree.graft(path, fresh);
        }
    }

    /// Opens the folder at `rel` below the open one.
    fn enter(&mut self, rel: &[usize], cx: &mut Context<Self>) {
        self.fill(&[&self.path, rel].concat());
        let Some(dir) = self.open() else { return };
        let node = open_folder(dir, rel);
        if rel.is_empty() || node.children.is_empty() {
            let key = pie::key(node);
            self.pie.bump(key);
            cx.notify();
            return;
        }
        let (start, end) = pie::span(dir, rel);
        self.path.extend_from_slice(rel);
        self.pie.active = None;
        self.show(Some(Jump::into(start, end)), cx);
    }

    /// Goes back out until `depth` folders below the scanned one are open.
    fn leave_to(&mut self, depth: usize, cx: &mut Context<Self>) {
        let State::Ready { tree, .. } = &self.state else {
            return;
        };
        if depth >= self.path.len() {
            return;
        }
        let rel = self.path.split_off(depth);
        let (start, end) = pie::span(open_folder(tree, &self.path), &rel);
        self.pie.active = None;
        self.show(Some(Jump::out_of(start, end)), cx);
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        match self.path.len() {
            0 => {
                self.close();
                self.volumes = scan::volumes();
                cx.notify();
            }
            depth => self.leave_to(depth - 1, cx),
        }
    }

    /// The child the pointer or keyboard is on.
    fn active_child(&self) -> Option<usize> {
        let key = self.pie.active?;
        self.open()?
            .children
            .iter()
            .position(|child| pie::key(child) == key)
    }

    fn select(&mut self, step: isize, cx: &mut Context<Self>) {
        let Some(dir) = self.open() else { return };
        let Some(last) = dir.children.len().checked_sub(1) else {
            return;
        };
        let index = match self.active_child() {
            Some(index) => index.saturating_add_signed(step).min(last),
            None => 0,
        };
        self.pie.active = Some(pie::key(&dir.children[index]));
        self.list.scroll_to_item(index, ScrollStrategy::Center);
        cx.notify();
    }

    fn reveal(&mut self, cx: &mut Context<Self>) {
        let mut path = self.path.clone();
        path.extend(self.active_child());
        cx.reveal_path(&self.path_of(&path));
    }

    /// The place on disk of the node at `path` below the scanned folder.
    fn path_of(&self, path: &[usize]) -> PathBuf {
        let mut place = self.folder.clone();
        if let State::Ready { tree, .. } = &self.state {
            let mut node = tree;
            for &index in path {
                node = &node.children[index];
                if node.kind != Kind::Small {
                    place.push(&*node.name);
                }
            }
        }
        place
    }

    fn choose_folder(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Scan".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = chosen.await
                && let Some(folder) = paths.into_iter().next()
            {
                this.update(cx, |this, cx| this.scan(folder, cx)).ok();
            }
        })
        .detach();
    }

    fn rescan(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.state, State::Start) {
            self.scan(self.folder.clone(), cx);
        }
    }

    fn on_pie_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if let Some((from, moved)) = &mut self.drag
            && event.dragging()
        {
            let delta = event.position - *from;
            if *moved || delta.magnitude() > 4.0 {
                *moved = true;
                *from = event.position;
                self.pie.orbit(delta.x.into(), delta.y.into());
                cx.notify();
            }
            return;
        }
        let hit = self.pie.hit(event.position).filter(|slice| slice.ring > 0);
        let active = hit.map(|slice| slice.key);
        if active != self.pie.active {
            self.pie.active = active;
            cx.notify();
        }
    }

    fn on_pie_click(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        if !matches!(self.drag.take(), Some((_, false))) || self.open().is_none() {
            return;
        }
        let Some(slice) = self.pie.hit(position) else {
            return;
        };
        if slice.ring == 0 {
            if !self.path.is_empty() {
                self.back(cx);
            }
        } else if slice.rel.is_empty() {
            let key = slice.key;
            self.pie.bump(key);
            cx.notify();
        } else {
            let rel = slice.rel.clone();
            self.enter(&rel, cx);
        }
    }

    /// The text in the hub: the slice in focus, else the open folder.
    fn caption(&self) -> Caption {
        match &self.state {
            State::Scanning { progress, .. } => {
                let total: u64 = progress
                    .top
                    .get()
                    .into_iter()
                    .flatten()
                    .map(|(_, size)| size.load(Relaxed))
                    .sum();
                Caption {
                    title: "Scanning".into(),
                    value: bytes(total).into(),
                    note: format!("{} files", commas(progress.files.load(Relaxed))).into(),
                }
            }
            State::Ready { tree, .. } => {
                let dir = open_folder(tree, &self.path);
                let share = |size: u64| {
                    let percent = size as f64 * 100.0 / dir.size.max(1) as f64;
                    if percent < 0.1 {
                        "under 0.1%".to_string()
                    } else {
                        format!("{percent:.1}%")
                    }
                };
                let item = |title, size| Caption {
                    title,
                    value: bytes(size).into(),
                    note: format!("{} of this folder", share(size)).into(),
                };
                if let Some(slice) = self.pie.active_slice() {
                    return item(slice.label.clone(), slice.size);
                }
                if let Some(index) = self.active_child() {
                    let child = &dir.children[index];
                    return item(pie::label(child), child.size);
                }
                Caption {
                    title: self.name_at(self.path.len()),
                    value: bytes(dir.size).into(),
                    note: format!("{} files", commas(dir.files.into())).into(),
                }
            }
            _ => Caption {
                title: "".into(),
                value: "".into(),
                note: "".into(),
            },
        }
    }

    /// The name of the folder `depth` levels below the scanned one on the open path.
    fn name_at(&self, depth: usize) -> SharedString {
        let place = self.path_of(&self.path[..depth]);
        if let Some(volume) = self.volumes.iter().find(|volume| volume.path == place) {
            return volume.name.clone().into();
        }
        match place.file_name() {
            Some(name) => name.to_string_lossy().into_owned().into(),
            None => place.display().to_string().into(),
        }
    }

    fn button(&self, id: &'static str, icon: &'static str, text: &'static str) -> Stateful<Div> {
        let hover = self.theme.hover;
        div()
            .id(id)
            .flex()
            .items_center()
            .gap(px(6.0))
            .h(px(28.0))
            .px(px(9.0))
            .rounded(px(7.0))
            .cursor_pointer()
            .text_color(self.theme.text_dim)
            .hover(move |style| style.bg(hover))
            .child(self.icon(icon, self.theme.text_dim))
            .when(!text.is_empty(), |button| button.child(text))
    }

    fn icon(&self, name: &'static str, color: Hsla) -> impl IntoElement + use<> {
        svg()
            .path(name)
            .size(px(15.0))
            .flex_none()
            .text_color(color)
    }

    fn title_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let own_controls = matches!(window.window_decorations(), Decorations::Client { .. });
        let traffic_lights = cfg!(target_os = "macos") && !window.is_fullscreen();
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.0))
            .h(px(46.0))
            .pl(if traffic_lights { px(84.0) } else { px(12.0) })
            .pr(px(10.0))
            .when(own_controls, |bar| {
                bar.on_mouse_down(MouseButton::Left, |event, window, _| {
                    if event.click_count == 2 {
                        window.zoom_window();
                    } else {
                        window.start_window_move();
                    }
                })
                .on_mouse_down(MouseButton::Right, |event, window, _| {
                    window.show_window_menu(event.position);
                })
            })
            .child(self.breadcrumbs(cx))
            .when(!matches!(self.state, State::Start), |bar| {
                bar.child(
                    self.button("rescan", "refresh-cw", "Rescan")
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(|this, _, _, cx| this.rescan(cx))),
                )
                .child(
                    self.button("choose", "folder-open", "Choose folder")
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(|this, _, _, cx| this.choose_folder(cx))),
                )
            })
            .when(own_controls, |bar| {
                let controls: [(_, _, fn(&mut Window)); 3] = [
                    ("minimize", "minus", |window| window.minimize_window()),
                    ("maximize", "square", |window| window.zoom_window()),
                    ("close", "x", |window| window.remove_window()),
                ];
                bar.children(controls.map(|(id, icon, act)| {
                    self.button(id, icon, "")
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |_, window, _| act(window))
                }))
            })
    }

    fn breadcrumbs(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let trail = div()
            .flex()
            .flex_1()
            .items_center()
            .min_w_0()
            .overflow_hidden();
        if matches!(self.state, State::Start) {
            return trail;
        }
        let depth = self.path.len();
        // The scanned folder and the last few; what is between them folds into an ellipsis.
        let shown = (0..=depth).filter(|&level| level == 0 || level + 3 > depth);
        trail
            .child(
                self.button("back", "arrow-left", "")
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(|this, _, _, cx| this.back(cx))),
            )
            .children(shown.map(|level| {
                let (last, hover) = (level == depth, self.theme.hover);
                let skipped = level > 1 && level + 2 == depth;
                div()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .when(level > 0, |crumb| {
                        crumb.child(self.icon("chevron-right", self.theme.text_faint))
                    })
                    .when(skipped, |crumb| {
                        crumb
                            .child(
                                div()
                                    .px(px(4.0))
                                    .text_color(self.theme.text_faint)
                                    .child("…"),
                            )
                            .child(self.icon("chevron-right", self.theme.text_faint))
                    })
                    .child(
                        div()
                            .id(("crumb", level))
                            .px(px(7.0))
                            .py(px(4.0))
                            .rounded(px(6.0))
                            .max_w(px(190.0))
                            .truncate()
                            .text_color(if last {
                                self.theme.text
                            } else {
                                self.theme.text_dim
                            })
                            .when(last, |crumb| crumb.font_weight(FontWeight::MEDIUM))
                            .when(!last, |crumb| {
                                crumb.cursor_pointer().hover(move |style| style.bg(hover))
                            })
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |this, _, _, cx| this.leave_to(level, cx)))
                            .child(self.name_at(level)),
                    )
            }))
    }

    fn pie_area(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (this, caption) = (cx.entity(), self.caption());
        let pointing = self.pie.active.is_some() && self.drag.is_none();
        div()
            .id("pie")
            .flex_1()
            .min_w_0()
            .h_full()
            .cursor(if pointing {
                CursorStyle::PointingHand
            } else {
                CursorStyle::Arrow
            })
            .on_mouse_move(cx.listener(|this, event, _, cx| this.on_pie_move(event, cx)))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !hovered && this.pie.active.take().is_some() {
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseDownEvent, _, _| {
                    this.drag = Some((event.position, false));
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseUpEvent, _, cx| {
                    this.on_pie_click(event.position, cx);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.drag = None),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, cx| {
                        this.update(cx, |this, cx| {
                            this.pie.paint(bounds, &caption, &this.theme, window, cx);
                        });
                    },
                )
                .size_full(),
            )
    }

    /// One line of the list: a colour dot, icon, name, size and share of the folder.
    #[allow(clippy::too_many_arguments)]
    fn row(
        &self,
        id: usize,
        name: SharedString,
        size: u64,
        total: u64,
        icon: &'static str,
        color: Hsla,
        active: bool,
    ) -> Stateful<Div> {
        let share = (size as f64 / total.max(1) as f64) as f32;
        let theme = &self.theme;
        div()
            .id(id)
            .flex()
            .flex_col()
            .justify_center()
            .gap(px(7.0))
            .h(ROW_HEIGHT)
            .w_full()
            .px(px(10.0))
            .rounded(px(8.0))
            .when(active, |row| row.bg(theme.hover))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(9.0))
                    .child(self.icon(icon, theme.text_dim))
                    .child(div().flex_1().min_w_0().truncate().child(name))
                    .child(
                        div()
                            .flex_none()
                            .text_color(theme.text_dim)
                            .child(bytes(size)),
                    ),
            )
            .child(
                div().h(px(3.0)).rounded_full().bg(theme.field).child(
                    div()
                        .h_full()
                        .min_w(px(3.0))
                        .w(relative(share))
                        .rounded_full()
                        .bg(color),
                ),
            )
    }

    fn list(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = &self.theme;
        let panel = div()
            .flex()
            .flex_col()
            .flex_none()
            .w(LIST_WIDTH)
            .h_full()
            .pb(px(8.0));
        let heading = |text: String| {
            div()
                .flex_none()
                .px(px(18.0))
                .pt(px(16.0))
                .pb(px(8.0))
                .text_size(px(12.0))
                .text_color(theme.text_faint)
                .child(text)
        };
        if let State::Scanning { progress, .. } = &self.state {
            let found = Self::found(progress);
            let total = found.iter().map(|(_, _, size)| size).sum();
            let rows = found.into_iter().take(30).map(|(index, name, size)| {
                self.row(
                    index,
                    name,
                    size,
                    total,
                    "folder",
                    theme.other.into(),
                    false,
                )
            });
            let rows = div()
                .flex_1()
                .min_h_0()
                .px(px(8.0))
                .overflow_hidden()
                .children(rows);
            return panel
                .child(heading("Found so far".into()))
                .child(rows)
                .into_any_element();
        }
        let Some(dir) = self.open() else {
            return panel.into_any_element();
        };
        let count = dir.children.len();
        let items = uniform_list(
            "items",
            count,
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                let Some(dir) = this.open() else {
                    return Vec::new();
                };
                range
                    .map(|index| {
                        let child = &dir.children[index];
                        let key = pie::key(child);
                        let color = pie::own_color(dir, index, &this.theme);
                        let (name, icon) = match child.kind {
                            Kind::Dir => (pie::label(child), "folder"),
                            Kind::File => (pie::label(child), "file"),
                            Kind::Small => {
                                let word = if child.files == 1 { "file" } else { "files" };
                                let files = commas(child.files.into());
                                (format!("{files} small {word}").into(), "files")
                            }
                        };
                        let active = this.pie.active == Some(key);
                        let color = color.unwrap_or(this.theme.other).into();
                        this.row(index, name, child.size, dir.size, icon, color, active)
                            .when(child.opens(), |row| row.cursor_pointer())
                            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                                if *hovered {
                                    this.pie.active = Some(key);
                                } else if this.pie.active == Some(key) {
                                    this.pie.active = None;
                                }
                                cx.notify();
                            }))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.enter(&[index], cx);
                            }))
                    })
                    .collect()
            }),
        )
        .track_scroll(&self.list)
        .px(px(8.0))
        .flex_1()
        .min_h_0();
        let word = if count == 1 { "item" } else { "items" };
        panel
            .child(heading(format!(
                "{} {word}, largest first",
                commas(count as u64)
            )))
            .child(items)
            .with_animation(
                ("list", self.visit),
                Animation::new(Duration::from_millis(320)).with_easing(ease_out_quint()),
                |panel, t| panel.opacity(t).pl(px(14.0 * (1.0 - t))),
            )
            .into_any_element()
    }

    fn start(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = &self.theme;
        let (field, hover) = (theme.field, theme.hover);
        let card = move |id: usize| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(14.0))
                .px(px(16.0))
                .py(px(13.0))
                .rounded(px(10.0))
                .bg(field)
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
        };
        let disks =
            self.volumes.iter().enumerate().map(|(i, volume)| {
                let used = volume.total.saturating_sub(volume.free);
                let share = (used as f64 / volume.total as f64) as f32;
                // Red once less than a tenth is free.
                let color = theme.slices[if share > 0.9 { 7 } else { 0 }];
                let path = volume.path.clone();
                card(i)
                    .on_click(cx.listener(move |this, _, _, cx| this.scan(path.clone(), cx)))
                    .child(self.icon("hard-drive", theme.text_dim))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex()
                                    .justify_between()
                                    .gap(px(12.0))
                                    .child(div().truncate().child(volume.name.clone()))
                                    .child(div().flex_none().text_color(theme.text_dim).child(
                                        format!(
                                            "{} free of {}",
                                            bytes(volume.free),
                                            bytes(volume.total)
                                        ),
                                    )),
                            )
                            .child(
                                div().h(px(4.0)).rounded_full().bg(theme.sheet).child(
                                    div().h_full().w(relative(share)).rounded_full().bg(color),
                                ),
                            ),
                    )
            });
        let home = std::env::home_dir().map(|home| {
            card(usize::MAX)
                .flex_1()
                .on_click(cx.listener(move |this, _, _, cx| this.scan(home.clone(), cx)))
                .child(self.icon("house", theme.text_dim))
                .child("Home folder")
        });
        let choose = card(usize::MAX - 1)
            .flex_1()
            .on_click(cx.listener(|this, _, _, cx| this.choose_folder(cx)))
            .child(self.icon("folder-open", theme.text_dim))
            .child("Choose a folder");
        let failure = match &self.state {
            State::Failed(message) => Some(message.clone()),
            _ => None,
        };
        div().flex().flex_1().items_center().justify_center().child(
            div()
                .flex()
                .flex_col()
                .w(px(460.0))
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(24.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("What's filling your disk?"),
                )
                .child(
                    div()
                        .pb(px(14.0))
                        .text_color(theme.text_dim)
                        .child("Pick a disk or folder and fly through it."),
                )
                .children(
                    failure.map(|message| {
                        div().pb(px(8.0)).text_color(theme.slices[7]).child(message)
                    }),
                )
                .children(disks)
                .child(div().flex().gap(px(8.0)).children(home).child(choose))
                .with_animation(
                    "start",
                    Animation::new(Duration::from_millis(420)).with_easing(ease_out_quint()),
                    |start, t| start.opacity(t).pt(px(16.0 * (1.0 - t))),
                ),
        )
    }

    fn status_bar(&self) -> impl IntoElement + use<> {
        let theme = &self.theme;
        let command = if cfg!(target_os = "macos") {
            "⌘"
        } else {
            "Ctrl "
        };
        let hint = |keys: String, text: &'static str| {
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .px(px(5.0))
                        .rounded(px(4.0))
                        .bg(theme.field)
                        .child(keys),
                )
                .child(text)
        };
        let (left, denied) = match &self.state {
            State::Ready { tree, took, denied } => (
                format!(
                    "{} files in {:.1} s",
                    commas(tree.files.into()),
                    took.as_secs_f32()
                ),
                *denied,
            ),
            State::Scanning { started, .. } => (format!("{} s", started.elapsed().as_secs()), 0),
            _ => (String::new(), 0),
        };
        let word = if denied == 1 { "folder" } else { "folders" };
        let settings = cfg!(target_os = "macos")
            .then_some("x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles");
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(16.0))
            .h(px(32.0))
            .px(px(16.0))
            .text_size(px(11.5))
            .text_color(theme.text_faint)
            .child(left)
            .when(denied > 0, |bar| {
                bar.child(
                    div()
                        .id("denied")
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .child(self.icon("lock", theme.text_faint))
                        .child(format!("{} {word} not readable", commas(denied)))
                        .when_some(settings, |note, url| {
                            note.cursor_pointer()
                                .child("(allow Full Disk Access)")
                                .on_click(move |_, _, cx| cx.open_url(url))
                        }),
                )
            })
            .child(div().flex_1())
            .when(matches!(self.state, State::Ready { .. }), |bar| {
                bar.child(hint("↑ ↓ ↵".into(), "Browse"))
                    .child(hint("Esc".into(), "Back"))
                    .child(hint(format!("{command}E"), "Show in file manager"))
            })
            .when(matches!(self.state, State::Scanning { .. }), |bar| {
                bar.child(hint("Esc".into(), "Cancel"))
            })
    }
}

impl Render for Dyskovery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f32().min(1.0 / 30.0);
        self.last_frame = now;
        let calm = cx.reduce_motion();
        if matches!(self.state, State::Scanning { .. }) && !calm {
            self.pie.spin(dt);
        }
        if self.pie.step(dt, calm) {
            window.request_animation_frame();
        }

        let start = matches!(self.state, State::Start | State::Failed(_));
        let sheet = div()
            .flex()
            .flex_1()
            .min_h_0()
            .mx(px(8.0))
            .rounded(px(10.0))
            .bg(self.theme.sheet)
            .overflow_hidden()
            .map(|sheet| {
                if start {
                    sheet.child(self.start(cx))
                } else {
                    sheet.child(self.pie_area(cx)).child(self.list(cx))
                }
            });
        let content = div()
            .flex()
            .flex_col()
            .size_full()
            .key_context("Dyskovery")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Back, _, cx| {
                // Leaving a finished scan takes the button: one key press too many must not lose it.
                let at_top = this.open().is_some() && this.path.is_empty();
                if !at_top && !matches!(this.state, State::Start) {
                    this.back(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Enter, _, cx| {
                if let Some(index) = this.active_child() {
                    this.enter(&[index], cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Next, _, cx| this.select(1, cx)))
            .on_action(cx.listener(|this, _: &Previous, _, cx| this.select(-1, cx)))
            .on_action(cx.listener(|this, _: &Rescan, _, cx| this.rescan(cx)))
            .on_action(cx.listener(|this, _: &OpenFolder, _, cx| this.choose_folder(cx)))
            .on_action(cx.listener(|this, _: &Reveal, _, cx| {
                if this.open().is_some() {
                    this.reveal(cx);
                }
            }))
            .font_family(crate::FONT)
            // Digits of equal width, so changing numbers do not jitter.
            .font_features(FontFeatures(Arc::new(vec![("tnum".into(), 1)])))
            .text_size(px(13.0))
            .text_color(self.theme.text)
            .bg(self.theme.desk)
            .child(self.title_bar(window, cx))
            .child(sheet)
            .child(self.status_bar());
        frame(content, window)
    }
}

/// The key of the hub during a scan; subfolders have small keys counted from 1.
const HUB_KEY: usize = usize::MAX;

fn open_folder<'a>(tree: &'a Node, path: &[usize]) -> &'a Node {
    path.iter().fold(tree, |node, &index| &node.children[index])
}

/// On desktops that leave the frame to the app (GNOME on Wayland, Debian's default), adds the
/// shadow, round corners and edges to resize by.
fn frame(content: Div, window: &mut Window) -> Div {
    const EDGE: Pixels = px(10.0);
    let Decorations::Client { tiling } = window.window_decorations() else {
        return content;
    };
    window.set_client_inset(EDGE);
    let edge_at = move |position: Point<Pixels>, window: &Window| {
        let size = window.viewport_size();
        let left = position.x < EDGE && !tiling.left;
        let right = position.x > size.width - EDGE && !tiling.right;
        let top = position.y < EDGE && !tiling.top;
        let bottom = position.y > size.height - EDGE && !tiling.bottom;
        Some(match (top, bottom, left, right) {
            (true, _, true, _) => ResizeEdge::TopLeft,
            (true, _, _, true) => ResizeEdge::TopRight,
            (_, true, true, _) => ResizeEdge::BottomLeft,
            (_, true, _, true) => ResizeEdge::BottomRight,
            (true, ..) => ResizeEdge::Top,
            (_, true, ..) => ResizeEdge::Bottom,
            (_, _, true, _) => ResizeEdge::Left,
            (_, _, _, true) => ResizeEdge::Right,
            _ => return None,
        })
    };
    let cursor = match edge_at(window.mouse_position(), window) {
        Some(ResizeEdge::Top | ResizeEdge::Bottom) => CursorStyle::ResizeUpDown,
        Some(ResizeEdge::Left | ResizeEdge::Right) => CursorStyle::ResizeLeftRight,
        Some(ResizeEdge::TopLeft | ResizeEdge::BottomRight) => CursorStyle::ResizeUpLeftDownRight,
        Some(ResizeEdge::TopRight | ResizeEdge::BottomLeft) => CursorStyle::ResizeUpRightDownLeft,
        None => CursorStyle::Arrow,
    };
    let floating = !tiling.is_tiled();
    div()
        .size_full()
        .cursor(cursor)
        .when(!tiling.top, |frame| frame.pt(EDGE))
        .when(!tiling.bottom, |frame| frame.pb(EDGE))
        .when(!tiling.left, |frame| frame.pl(EDGE))
        .when(!tiling.right, |frame| frame.pr(EDGE))
        .on_mouse_move(|_, window, _| window.refresh())
        .on_mouse_down(MouseButton::Left, move |event, window, _| {
            if let Some(edge) = edge_at(event.position, window) {
                window.start_window_resize(edge);
            }
        })
        .child(
            content
                .cursor(CursorStyle::Arrow)
                .on_mouse_move(|_, _, cx| cx.stop_propagation())
                .when(floating, |content| {
                    content.rounded(px(12.0)).overflow_hidden().shadow_lg()
                }),
        )
}

/// A size in the decimal units that Finder and GNOME Files show.
pub fn bytes(size: u64) -> String {
    const UNITS: [&str; 5] = ["KB", "MB", "GB", "TB", "PB"];
    if size < 1000 {
        return format!("{size} B");
    }
    let mut value = size as f64 / 1000.0;
    let mut unit = 0;
    // 999.5 would print as "1000".
    while value >= 999.5 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    let digits = usize::from(value < 99.95 && unit > 0);
    format!("{value:.digits$} {}", UNITS[unit])
}

fn commas(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_naturally() {
        let cases = [
            (0, "0 B"),
            (999, "999 B"),
            (4096, "4 KB"),
            (999_600, "1.0 MB"),
            (12_440_000_000, "12.4 GB"),
            (182_000_000_000, "182 GB"),
        ];
        for (size, text) in cases {
            assert_eq!(bytes(size), text);
        }
        assert_eq!(commas(1_204_332), "1,204,332");
        assert_eq!(commas(100), "100");
    }
}
