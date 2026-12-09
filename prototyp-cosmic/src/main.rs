//! Prüfstein-Prototyp mit libcosmic (iced), zum Vergleich mit `prototyp/` (GTK4). Wegwerfcode.
//!
//! Dieselben drei Prüfungen: 100 000 Dateien flüssig, Herausziehen in andere Programme,
//! Zwischenablage mit Nautilus. Eigene Umsetzung; aus COSMIC Files (GPL-3.0) ist kein Code übernommen.
//!
//! Aufruf: dm-pruefstein-cosmic [ORDNER]

mod files;

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use cosmic::app::{Core, Settings, Task};
use cosmic::iced::clipboard::dnd::DndAction;
use cosmic::iced::keyboard::{self, Key, Modifiers, key::Named};
use cosmic::iced::widget::scrollable::{AbsoluteOffset, Viewport};
use cosmic::iced::{Alignment, Length, Size, event, futures::SinkExt};
use cosmic::prelude::*;
use cosmic::widget::{self, Id, icon};

use files::{Clip, FileList, Item, natural_cmp};

const ROW_H: f32 = 28.0;
const BATCH: usize = 5000;
const FLUSH: Duration = Duration::from_millis(500);

fn main() -> cosmic::iced::Result {
    let start = std::env::args()
        .nth(1)
        .map(|a| std::fs::canonicalize(&a).unwrap_or_else(|_| PathBuf::from(a)))
        .unwrap_or_else(|| std::env::home_dir().unwrap_or_else(|| PathBuf::from("/")));
    let settings = Settings::default().size(Size::new(1100.0, 720.0));
    cosmic::app::run::<App>(settings, start)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Col {
    Name,
    Size,
    Modified,
    Kind,
}

#[derive(Clone, Debug)]
enum Msg {
    Batch(u64, Vec<Item>, bool, Option<String>),
    Scrolled(Viewport),
    Press(usize),
    Open(usize),
    Sort(Col),
    PathEdit(String),
    PathSubmit,
    FilterEdit(String),
    Key(Key, Modifiers),
    Modifiers(Modifiers),
    Pasted(Option<Clip>),
    Dropped(Option<FileList>, DndAction),
    TransferDone(String),
}

struct App {
    core: Core,
    dir: PathBuf,
    history: Vec<PathBuf>,
    items: Vec<Item>,
    /// Indizes in `items`: gefiltert und sortiert
    shown: Vec<usize>,
    sort: (Col, bool),
    filter: String,
    show_hidden: bool,
    selected: HashSet<usize>,
    /// Position in `shown` der zuletzt angeklickten Zeile (für Umschalt und Pfeiltasten)
    cursor: Option<usize>,
    modifiers: Modifiers,
    scroll_y: f32,
    viewport_h: f32,
    path_input: String,
    generation: u64,
    t0: Instant,
    first_ms: Option<f64>,
    sort_ms: f64,
    info: String,
    note: String,
    list_id: Id,
    path_id: Id,
    filter_id: Id,
}

impl cosmic::Application for App {
    type Executor = cosmic::executor::Default;
    type Flags = PathBuf;
    type Message = Msg;
    const APP_ID: &'static str = "io.github.tomcslk.DmPruefsteinCosmic";

    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(core: Core, start: PathBuf) -> (Self, Task<Msg>) {
        let mut app = App {
            core,
            dir: start.clone(),
            history: Vec::new(),
            items: Vec::new(),
            shown: Vec::new(),
            sort: (Col::Name, true),
            filter: String::new(),
            show_hidden: false,
            selected: HashSet::new(),
            cursor: None,
            modifiers: Modifiers::empty(),
            scroll_y: 0.0,
            viewport_h: 600.0,
            path_input: String::new(),
            generation: 0,
            t0: Instant::now(),
            first_ms: None,
            sort_ms: 0.0,
            info: String::new(),
            note: String::new(),
            list_id: Id::unique(),
            path_id: Id::unique(),
            filter_id: Id::unique(),
        };
        let task = app.load(start);
        (app, task)
    }

    fn header_start(&self) -> Vec<Element<'_, Msg>> {
        vec![
            widget::button::icon(icon::from_name("go-previous-symbolic"))
                .on_press(Msg::Key(Key::Named(Named::ArrowLeft), Modifiers::ALT))
                .into(),
            widget::button::icon(icon::from_name("go-up-symbolic"))
                .on_press(Msg::Key(Key::Named(Named::ArrowUp), Modifiers::ALT))
                .into(),
        ]
    }

    fn header_center(&self) -> Vec<Element<'_, Msg>> {
        vec![
            widget::text_input("Pfad", &self.path_input)
                .id(self.path_id.clone())
                .on_input(Msg::PathEdit)
                .on_submit(|_| Msg::PathSubmit)
                .width(Length::Fixed(520.0))
                .into(),
        ]
    }

    fn header_end(&self) -> Vec<Element<'_, Msg>> {
        vec![
            widget::search_input("Filtern (Strg+F)", &self.filter)
                .id(self.filter_id.clone())
                .on_input(Msg::FilterEdit)
                .on_clear(Msg::FilterEdit(String::new()))
                .width(Length::Fixed(200.0))
                .into(),
        ]
    }

    fn footer(&self) -> Option<Element<'_, Msg>> {
        let mut line = self.info.clone();
        if self.shown.len() != self.items.len() {
            line.push_str(&format!(" · {} angezeigt", self.shown.len()));
        }
        if !self.selected.is_empty() {
            line.push_str(&format!(" · {} ausgewählt", self.selected.len()));
        }
        if !self.note.is_empty() {
            line.push_str(&format!(" · {}", self.note));
        }
        Some(widget::container(widget::text::caption(line)).padding([4, 12]).into())
    }

    fn subscription(&self) -> cosmic::iced::Subscription<Msg> {
        event::listen_with(|ev, status, _| match ev {
            cosmic::iced::Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => Some(Msg::Modifiers(m)),
            cosmic::iced::Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. })
                if status == event::Status::Ignored =>
            {
                Some(Msg::Key(key, modifiers))
            }
            _ => None,
        })
    }

    fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Batch(generation, items, done, error) => {
                if generation != self.generation {
                    return Task::none();
                }
                if let Some(e) = error {
                    self.note = format!("Fehler: {e}");
                }
                self.items.extend(items);
                self.first_ms.get_or_insert(self.t0.elapsed().as_secs_f64() * 1e3);
                self.refresh();
                let total = self.t0.elapsed().as_secs_f64() * 1e3;
                self.info = if done {
                    let s = format!(
                        "{} Einträge, erste Zeilen nach {:.0} ms, vollständig nach {total:.0} ms (davon Sortieren {:.0} ms)",
                        self.items.len(),
                        self.first_ms.unwrap_or(total),
                        self.sort_ms
                    );
                    eprintln!("{}: {s}", self.dir.display());
                    s
                } else {
                    format!("lädt … {}", self.items.len())
                };
            }
            Msg::Scrolled(v) => {
                self.scroll_y = v.absolute_offset().y;
                self.viewport_h = v.bounds().height;
            }
            Msg::Press(pos) => self.press(pos),
            Msg::Open(pos) => return self.open(pos),
            Msg::Sort(col) => {
                self.sort = if self.sort.0 == col { (col, !self.sort.1) } else { (col, true) };
                self.refresh();
            }
            Msg::PathEdit(s) => self.path_input = s,
            Msg::PathSubmit => return self.navigate(PathBuf::from(self.path_input.trim())),
            Msg::FilterEdit(s) => {
                self.filter = s.to_lowercase();
                self.refresh();
            }
            Msg::Modifiers(m) => self.modifiers = m,
            Msg::Key(key, m) => return self.key(key, m),
            Msg::Pasted(Some(clip)) => return self.transfer(clip.paths, clip.cut),
            Msg::Pasted(None) => self.note = "Keine Dateien in der Zwischenablage".into(),
            Msg::Dropped(Some(list), action) => return self.transfer(list.0, action == DndAction::Move),
            Msg::Dropped(None, _) => {}
            Msg::TransferDone(note) => {
                self.note = note;
                return self.load(self.dir.clone());
            }
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Msg> {
        let header = widget::Row::new()
            .push(self.col_button("Name", Col::Name, Length::Fill))
            .push(self.col_button("Größe", Col::Size, Length::Fixed(110.0)))
            .push(self.col_button("Geändert", Col::Modified, Length::Fixed(150.0)))
            .push(self.col_button("Typ", Col::Kind, Length::Fixed(160.0)))
            .padding([0, 12]);

        // Nur die sichtbaren Zeilen bauen; davor und dahinter Platzhalter in voller Höhe.
        let n = self.shown.len();
        let first = ((self.scroll_y / ROW_H).floor() as usize).min(n);
        let count = (self.viewport_h / ROW_H).ceil() as usize + 2;
        let last = (first + count).min(n);
        let mut rows = widget::Column::new().push(widget::space::vertical().height(Length::Fixed(first as f32 * ROW_H)));
        for pos in first..last {
            rows = rows.push(self.row(pos));
        }
        rows = rows.push(widget::space::vertical().height(Length::Fixed((n - last) as f32 * ROW_H)));

        let list = widget::scrollable(rows)
            .id(self.list_id.clone())
            .on_scroll(Msg::Scrolled)
            .height(Length::Fill)
            .width(Length::Fill);

        // Herausziehen: die Auswahl als Dateiliste (text/uri-list und GNOME-Format)
        let files: Vec<PathBuf> = self.selected_paths();
        let source = widget::dnd_source::<Msg, FileList>(list).drag_content(move || FileList(files.clone()));
        // Ablegen von außen
        let target = widget::dnd_destination::DndDestination::for_data::<FileList>(source, Msg::Dropped);

        widget::Column::new().push(header).push(target).spacing(4).into()
    }
}

impl App {
    fn col_button<'a>(&self, title: &'a str, col: Col, width: Length) -> Element<'a, Msg> {
        let arrow = match self.sort {
            (c, true) if c == col => " ▲",
            (c, false) if c == col => " ▼",
            _ => "",
        };
        widget::button::text(format!("{title}{arrow}")).on_press(Msg::Sort(col)).width(width).into()
    }

    fn row(&self, pos: usize) -> Element<'_, Msg> {
        let idx = self.shown[pos];
        let it = &self.items[idx];
        let icon_name = if it.is_dir { "folder-symbolic" } else { "text-x-generic-symbolic" };
        let content = widget::Row::new()
            .push(icon::from_name(icon_name).size(16).icon())
            .push(widget::text::body(it.display.as_str()).width(Length::Fill))
            .push(widget::text::body(if it.is_dir { String::new() } else { files::format_size(it.size) }).width(Length::Fixed(110.0)))
            .push(widget::text::body(files::format_time(it.mtime)).width(Length::Fixed(150.0)))
            .push(widget::text::body(it.kind()).width(Length::Fixed(160.0)))
            .spacing(8)
            .align_y(Alignment::Center)
            .height(Length::Fixed(ROW_H))
            .padding([0, 12]);
        let mut cell = widget::container(content).width(Length::Fill);
        if self.selected.contains(&idx) {
            cell = cell.class(cosmic::theme::Container::Primary);
        }
        widget::mouse_area(cell).on_press(Msg::Press(pos)).on_double_click(Msg::Open(pos)).into()
    }

    fn selected_paths(&self) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = self.selected.iter().map(|&i| self.dir.join(&self.items[i].name)).collect();
        v.sort();
        v
    }

    /// Filtern und sortieren (Ordner zuerst), im Oberflächen-Thread; gemessen.
    fn refresh(&mut self) {
        let t = Instant::now();
        let (col, asc) = self.sort;
        let items = &self.items;
        self.shown = (0..items.len())
            .filter(|&i| (self.show_hidden || !items[i].hidden) && (self.filter.is_empty() || items[i].key.contains(&self.filter)))
            .collect();
        self.shown.sort_unstable_by(|&a, &b| {
            let (a, b) = (&items[a], &items[b]);
            let o = match col {
                Col::Name => natural_cmp(a.key.as_bytes(), b.key.as_bytes()),
                Col::Size => a.size.cmp(&b.size),
                Col::Modified => a.mtime.cmp(&b.mtime),
                Col::Kind => a.kind().cmp(b.kind()),
            };
            b.is_dir.cmp(&a.is_dir).then(if asc { o } else { o.reverse() })
        });
        self.sort_ms += t.elapsed().as_secs_f64() * 1e3;
        let visible: HashSet<usize> = self.shown.iter().copied().collect();
        self.selected.retain(|i| visible.contains(i));
    }

    fn press(&mut self, pos: usize) {
        let idx = self.shown[pos];
        if self.modifiers.control() {
            if !self.selected.remove(&idx) {
                self.selected.insert(idx);
            }
        } else if self.modifiers.shift()
            && let Some(c) = self.cursor
        {
            let (a, b) = if c <= pos { (c, pos) } else { (pos, c) };
            self.selected = self.shown[a..=b].iter().copied().collect();
            return;
        } else if !self.selected.contains(&idx) {
            self.selected = HashSet::from([idx]);
        }
        self.cursor = Some(pos);
    }

    fn open(&mut self, pos: usize) -> Task<Msg> {
        let it = &self.items[self.shown[pos]];
        let path = self.dir.join(&it.name);
        if it.is_dir {
            self.navigate(path)
        } else {
            let _ = std::process::Command::new("xdg-open").arg(&path).spawn();
            Task::none()
        }
    }

    fn navigate(&mut self, path: PathBuf) -> Task<Msg> {
        if path != self.dir {
            self.history.push(self.dir.clone());
        }
        self.load(path)
    }

    /// Liest den Ordner in einem Hintergrund-Thread; erster Stapel sofort, danach höchstens alle 500 ms.
    fn load(&mut self, dir: PathBuf) -> Task<Msg> {
        self.generation += 1;
        let generation = self.generation;
        self.dir = dir.clone();
        self.path_input = dir.display().to_string();
        self.items.clear();
        self.shown.clear();
        self.selected.clear();
        self.cursor = None;
        self.t0 = Instant::now();
        self.first_ms = None;
        self.sort_ms = 0.0;
        self.info = "lädt …".into();
        let stream = cosmic::iced::stream::channel(4, move |mut out: cosmic::iced::futures::channel::mpsc::Sender<Msg>| async move {
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            tokio::task::spawn_blocking(move || files::read_dir(&dir, BATCH, FLUSH, tx));
            while let Some((items, done, err)) = rx.recv().await {
                let _ = out.send(Msg::Batch(generation, items, done, err)).await;
            }
        });
        Task::batch([
            Task::run(stream, |m| cosmic::Action::App(m)),
            cosmic::iced::widget::scrollable::scroll_to(self.list_id.clone(), AbsoluteOffset { x: None, y: Some(0.0) }),
        ])
    }

    fn key(&mut self, key: Key, m: Modifiers) -> Task<Msg> {
        match key.as_ref() {
            Key::Character("c") if m.control() => return self.copy(false),
            Key::Character("x") if m.control() => return self.copy(true),
            Key::Character("v") if m.control() => {
                return cosmic::iced::clipboard::read_data::<Clip>().map(|c: Option<Clip>| cosmic::Action::App(Msg::Pasted(c)));
            }
            Key::Character("a") if m.control() => self.selected = self.shown.iter().copied().collect(),
            Key::Character("l") if m.control() => return widget::text_input::focus(self.path_id.clone()),
            Key::Character("f") if m.control() => return widget::text_input::focus(self.filter_id.clone()),
            Key::Character("h") if m.control() => {
                self.show_hidden = !self.show_hidden;
                self.refresh();
            }
            Key::Character("r") if m.control() => return self.load(self.dir.clone()),
            Key::Named(Named::F5) => return self.load(self.dir.clone()),
            Key::Named(Named::ArrowUp) if m.alt() => return self.up(),
            Key::Named(Named::Backspace) => return self.up(),
            Key::Named(Named::ArrowLeft) if m.alt() => {
                if let Some(p) = self.history.pop() {
                    return self.load(p);
                }
            }
            Key::Named(Named::ArrowDown | Named::ArrowUp) => {
                if self.shown.is_empty() {
                    return Task::none();
                }
                let down = matches!(key, Key::Named(Named::ArrowDown));
                let pos = match self.cursor {
                    None => 0,
                    Some(c) if down => (c + 1).min(self.shown.len() - 1),
                    Some(c) => c.saturating_sub(1),
                };
                self.cursor = Some(pos);
                self.selected = HashSet::from([self.shown[pos]]);
                return self.scroll_into_view(pos);
            }
            Key::Named(Named::Enter) => {
                if let Some(c) = self.cursor {
                    return self.open(c);
                }
            }
            _ => {}
        }
        Task::none()
    }

    fn up(&mut self) -> Task<Msg> {
        match self.dir.parent() {
            Some(p) => self.navigate(p.to_path_buf()),
            None => Task::none(),
        }
    }

    fn scroll_into_view(&self, pos: usize) -> Task<Msg> {
        let top = pos as f32 * ROW_H;
        let y = if top < self.scroll_y {
            top
        } else if top + ROW_H > self.scroll_y + self.viewport_h {
            top + ROW_H - self.viewport_h
        } else {
            return Task::none();
        };
        cosmic::iced::widget::scrollable::scroll_to(self.list_id.clone(), AbsoluteOffset { x: None, y: Some(y) })
    }

    fn copy(&mut self, cut: bool) -> Task<Msg> {
        let paths = self.selected_paths();
        if paths.is_empty() {
            return Task::none();
        }
        self.note = format!("{} {}", paths.len(), if cut { "ausgeschnitten" } else { "kopiert" });
        cosmic::iced::clipboard::write_data(Clip { paths, cut })
    }

    /// Kopieren/Verschieben in den angezeigten Ordner im Hintergrund; überschreibt nie, Ordner nur verschieben.
    fn transfer(&mut self, paths: Vec<PathBuf>, cut: bool) -> Task<Msg> {
        let dest = self.dir.clone();
        Task::perform(
            async move { tokio::task::spawn_blocking(move || files::transfer(&paths, &dest, cut)).await.unwrap_or_default() },
            |note| cosmic::Action::App(Msg::TransferDone(note)),
        )
    }
}
