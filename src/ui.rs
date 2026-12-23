//! Live aircraft table in the terminal.

use std::cmp::Ordering;
use std::sync::mpsc::TryRecvError;
use std::time::Duration;

use anyhow::Result;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::{Block, Cell, Row, Table, TableState};
use ratatui::{DefaultTerminal, Frame as Canvas};

use crate::aircraft::demod::{Demodulator, Stats};
use crate::aircraft::tracker::{Aircraft, SharedTracker, Tracker};
use crate::receiver::{Update, Updates};

#[derive(Clone, Copy, PartialEq)]
enum Sort {
    FirstSeen,
    Callsign,
    Altitude,
    Distance,
    Signal,
}

impl Sort {
    const ALL: [(Sort, &str); 5] = [
        (Sort::FirstSeen, "first seen"),
        (Sort::Callsign, "callsign"),
        (Sort::Altitude, "altitude"),
        (Sort::Distance, "distance"),
        (Sort::Signal, "signal"),
    ];
}

pub struct App {
    tracker: SharedTracker,
    source: String,
    map_url: Option<String>,
    stats: Stats,
    now: f64,
    dropped: u64,
    /// (time, total frames) samples for the message rate.
    rate_window: Vec<(f64, u64)>,
    sort: usize,
    table: TableState,
    ended: bool,
}

/// Heading, width, and importance (0 = always shown; higher is dropped sooner).
const COLUMNS: [(&str, u16, u8); 13] = [
    ("ICAO", 6, 0),
    ("Callsign", 8, 0),
    ("Squawk", 6, 5),
    ("Alt ft", 6, 0),
    ("Climb", 6, 6),
    ("Knots", 5, 1),
    ("Track", 5, 4),
    ("Lat", 8, 2),
    ("Lon", 9, 2),
    ("Dist nm", 7, 1),
    ("dB", 5, 7),
    ("Msgs", 6, 8),
    ("Age", 4, 3),
];
const DISTANCE_COLUMN: usize = 9;

/// Indices of the columns that fit in `width`.
fn visible_columns(width: u16, distance: bool) -> Vec<usize> {
    let mut shown: Vec<usize> =
        (0..COLUMNS.len()).filter(|&i| distance || i != DISTANCE_COLUMN).collect();
    for importance in (1..=8).rev() {
        let used: u16 = shown.iter().map(|&i| COLUMNS[i].1 + 1).sum::<u16>() - 1;
        if used <= width {
            break;
        }
        shown.retain(|&i| COLUMNS[i].2 != importance);
    }
    shown
}

impl App {
    pub fn new(tracker: SharedTracker, source: String, map_url: Option<String>) -> Self {
        Self {
            tracker,
            source,
            map_url,
            stats: Stats::default(),
            now: 0.0,
            dropped: 0,
            rate_window: Vec::new(),
            sort: 0,
            table: TableState::default(),
            ended: false,
        }
    }

    pub fn apply(&mut self, u: Update<Demodulator>) {
        let mut tracker = self.tracker.lock().unwrap();
        for f in &u.frames {
            tracker.update(f);
        }
        tracker.expire(u.now);
        tracker.problem = u.problem;
        drop(tracker);
        self.now = u.now;
        self.stats = u.stats;
        self.dropped = u.dropped;
        self.rate_window.push((u.now, u.stats.frames));
        self.rate_window.retain(|(t, _)| u.now - t <= 5.0);
    }

    fn rate(&self) -> f64 {
        match (self.rate_window.first(), self.rate_window.last()) {
            (Some(a), Some(b)) if b.0 > a.0 => (b.1 - a.1) as f64 / (b.0 - a.0),
            _ => 0.0,
        }
    }

    fn sorted<'a>(&self, tracker: &'a Tracker) -> Vec<&'a Aircraft> {
        let mut list: Vec<_> = tracker.confirmed().collect();
        // Missing values always go last.
        fn by<T>(a: Option<T>, b: Option<T>, cmp: impl Fn(&T, &T) -> Ordering) -> Ordering {
            match (a, b) {
                (Some(a), Some(b)) => cmp(&a, &b),
                (a, b) => b.is_some().cmp(&a.is_some()),
            }
        }
        list.sort_by(|a, b| {
            match Sort::ALL[self.sort].0 {
                Sort::FirstSeen => a.first_seen.total_cmp(&b.first_seen),
                Sort::Callsign => by(a.callsign.as_ref(), b.callsign.as_ref(), |a, b| a.cmp(b)),
                Sort::Altitude => by(a.altitude_ft, b.altitude_ft, |a, b| b.cmp(a)),
                Sort::Distance => {
                    by(tracker.distance_nm(a), tracker.distance_nm(b), f64::total_cmp)
                }
                Sort::Signal => b.rssi_dbfs.total_cmp(&a.rssi_dbfs),
            }
            .then(a.icao.cmp(&b.icao))
        });
        list
    }

    pub fn draw(&mut self, canvas: &mut Canvas) {
        let [top, body, bottom] =
            Layout::vertical([Constraint::Length(1), Constraint::Min(3), Constraint::Length(1)])
                .areas(canvas.area());

        let shared = self.tracker.clone();
        let tracker = shared.lock().unwrap();
        let list = self.sorted(&tracker);
        let mut status = format!(
            " Aircraft 1090 MHz | {:.0} msg/s | {} messages",
            self.rate(),
            self.stats.frames
        );
        if let Some(url) = &self.map_url {
            status += &format!(" | map {url}");
        }
        if self.dropped > 0 {
            status += &format!(" | {} blocks dropped", self.dropped);
        }
        if self.ended {
            status += " | ended";
        }
        status += &format!(" | {}", self.source);
        let mut style = Style::new().bold();
        if let Some(problem) = &tracker.problem {
            status = format!(" {problem} | reconnecting");
            style = style.fg(Color::Red);
        }
        canvas.render_widget(Line::from(status).style(style), top);

        let shown = visible_columns(body.width.saturating_sub(2), tracker.receiver().is_some());
        let header = shown.iter().map(|&i| COLUMNS[i].0);
        let widths = shown.iter().map(|&i| Constraint::Length(COLUMNS[i].1));
        let rows = list.iter().map(|a| self.row(a, tracker.distance_nm(a), &shown));
        let positioned = list.iter().filter(|a| a.fix.is_some()).count();
        let table = Table::new(rows, widths)
            .header(Row::new(header).style(Style::new().fg(Color::Cyan).bold()))
            .row_highlight_style(Style::new().add_modifier(Modifier::REVERSED))
            .block(Block::bordered().title(format!(
                " {} aircraft, {positioned} with position ",
                list.len()
            )));
        canvas.render_stateful_widget(table, body, &mut self.table);
        canvas.render_widget(
            Line::from(format!(
                " q quit | s sort: {} | up/down scroll | * airspeed",
                Sort::ALL[self.sort].1
            ))
            .style(Style::new().fg(Color::DarkGray)),
            bottom,
        );
    }

    fn row(&self, a: &Aircraft, distance: Option<f64>, shown: &[usize]) -> Row<'static> {
        fn text<T>(v: Option<T>, f: impl Fn(T) -> String) -> String {
            v.map(f).unwrap_or_else(|| "-".into())
        }
        let age = (self.now - a.last_seen).max(0.0);
        let altitude = if a.on_ground { "ground".into() } else { text(a.altitude_ft, |v| v.to_string()) };
        let cells = [
            format!("{:06X}", a.icao),
            text(a.callsign.clone(), |v| v),
            text(a.squawk.clone(), |v| v),
            altitude,
            text(a.vertical_fpm, |v| format!("{v:+}")),
            text(a.speed_kt, |v| format!("{v:.0}{}", if a.airspeed { "*" } else { "" })),
            text(a.heading, |v| format!("{v:03.0}")),
            text(a.fix, |v| format!("{:.4}", v.at.lat)),
            text(a.fix, |v| format!("{:.4}", v.at.lon)),
            text(distance, |v| format!("{v:.1}")),
            format!("{:.1}", a.rssi_dbfs),
            a.messages.to_string(),
            format!("{age:.0}"),
        ];
        let style = if a.emergency {
            Style::new().fg(Color::Red).bold()
        } else if age > 15.0 {
            Style::new().fg(Color::DarkGray)
        } else {
            Style::new()
        };
        Row::new(shown.iter().map(|&i| Cell::from(cells[i].clone()))).style(style)
    }

    /// Runs until the user quits. Returns the receiver's error, if it failed.
    pub fn run(mut self, terminal: &mut DefaultTerminal, updates: Updates<Demodulator>) -> Result<()> {
        loop {
            while !self.ended {
                match updates.try_recv() {
                    Ok(update) => self.apply(update?),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => self.ended = true,
                }
            }
            terminal.draw(|c| self.draw(c))?;
            if !event::poll(Duration::from_millis(200))? {
                continue;
            }
            let Event::Key(key) = event::read()? else { continue };
            if key.kind != KeyEventKind::Press {
                continue;
            }
            match key.code {
                KeyCode::Char('q') | KeyCode::Esc => return Ok(()),
                KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => return Ok(()),
                KeyCode::Char('s') => self.sort = (self.sort + 1) % Sort::ALL.len(),
                KeyCode::Down => self.table.select_next(),
                KeyCode::Up => self.table.select_previous(),
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aircraft::message::Frame;
    use std::sync::{Arc, Mutex};
    use ratatui::{Terminal, backend::TestBackend};

    #[test]
    fn columns_fit_the_terminal() {
        assert_eq!(visible_columns(120, true).len(), COLUMNS.len());
        for width in 30..120 {
            let used: u16 = visible_columns(width, true).iter().map(|&i| COLUMNS[i].1 + 1).sum();
            assert!(used - 1 <= width, "{width}");
        }
    }

    #[test]
    fn narrow_table_keeps_values_whole() {
        let mut app = App::new(Arc::new(Mutex::new(Tracker::new(None, 60.0))), "test".into(), None);
        let bytes = vec![0x8D, 0x48, 0x40, 0xD6, 0x20, 0x2C, 0xC3, 0x71, 0xC3, 0x2C, 0xE0, 0x57, 0x60, 0x98];
        let frame = Frame { icao: 0x4840D6, bytes, time: 0.0, rssi_dbfs: -10.0 };
        app.apply(Update {
            frames: vec![frame.clone(), frame],
            stats: Stats::default(),
            now: 1.0,
            dropped: 0,
            problem: None,
        });
        let mut terminal = Terminal::new(TestBackend::new(40, 10)).unwrap();
        terminal.draw(|c| app.draw(c)).unwrap();
        let screen = terminal.backend().to_string();
        assert!(screen.contains("4840D6 KLM1023"), "{screen}");
    }
}
