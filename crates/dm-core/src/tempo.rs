//! Geschwindigkeit einer Übertragung (7.8): das Tempo der letzten Sekunden, die Restzeit und der Verlauf über die ganze
//! Übertragung für das Diagramm im Fortschrittsfenster. Pausen und Wartezeiten (Fragen) zählen nicht mit.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// So weit zurück reicht das „aktuelle“ Tempo.
const WINDOW: Duration = Duration::from_secs(3);
/// Darunter ist ein Tempo noch geraten.
const ENOUGH: Duration = Duration::from_millis(400);
/// Kommt so lange nichts Neues, zählt das Warten mit: das Tempo sinkt, statt stehen zu bleiben.
const STALLED: Duration = Duration::from_millis(1500);
/// So viele Punkte hat der Verlauf höchstens, auch bei riesigen Übertragungen.
const POINTS: u64 = 200;

/// Ein Punkt des Verlaufs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    /// Anteil der Übertragung, 0 bis 1
    pub share: f64,
    /// Bytes je Sekunde
    pub rate: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Tempo {
    /// (Zeit, Bytes) der letzten Sekunden
    samples: VecDeque<(Instant, u64)>,
    history: Vec<Point>,
}

impl Tempo {
    pub fn add(&mut self, now: Instant, done: u64, total: u64) {
        if self.samples.back().is_some_and(|(_, b)| done < *b) {
            // Neuer Anlauf (mehrere Teile in einem Auftrag zählen je für sich)
            *self = Self::default();
        }
        self.samples.push_back((now, done));
        // Zwei bleiben immer: bei langsamen Geräten liegt zwischen zwei Meldungen mehr als das Fenster
        while self.samples.len() > 2 && now.duration_since(self.samples[1].0) > WINDOW {
            self.samples.pop_front();
        }
        if total == 0 {
            return;
        }
        let share = (done as f64 / total as f64).min(1.0);
        let last = self.history.last().map_or(0.0, |p| p.share);
        if share - last >= 1.0 / POINTS as f64
            && let Some(rate) = self.rate(now)
        {
            self.history.push(Point { share, rate });
        }
    }

    /// Angehalten oder eine Frage offen: danach neu messen. Der Verlauf bleibt.
    pub fn rest(&mut self) {
        self.samples.clear();
    }

    /// Bytes je Sekunde, `None`, solange es noch nichts zu messen gab.
    pub fn rate(&self, now: Instant) -> Option<f64> {
        let ((a, from), (b, to)) = (self.samples.front()?, self.samples.back()?);
        let end = if now.duration_since(*b) > STALLED { now } else { *b };
        let time = end.duration_since(*a);
        (time >= ENOUGH).then(|| (to - from) as f64 / time.as_secs_f64())
    }

    /// Restzeit in Sekunden für `left` Bytes, `None`, wenn sie sich nicht abschätzen lässt.
    pub fn left(&self, now: Instant, left: u64) -> Option<f64> {
        self.rate(now).filter(|r| *r >= 1.0).map(|r| left as f64 / r)
    }

    pub fn history(&self) -> &[Point] {
        &self.history
    }

    #[doc(hidden)]
    /// Verlauf vorgeben (Prüfbilder).
    pub fn with_history(history: Vec<Point>, now: Instant, done: u64) -> Self {
        let rate = history.last().map_or(0.0, |p| p.rate);
        let before = now.checked_sub(Duration::from_secs(1)).unwrap_or(now);
        Self { samples: [(before, done.saturating_sub(rate as u64)), (now, done)].into(), history }
    }
}

/// Oberes Ende der Skala für den Verlauf: etwas Luft über der Spitze, in runden Stufen, damit das Bild nicht ständig springt.
pub fn scale(peak: f64) -> f64 {
    let want = (peak * 1.15).max(1.0);
    let ten = 10f64.powf(want.log10().floor());
    [1.0, 1.6, 2.4, 4.0, 6.0, 10.0].iter().map(|s| s * ten).find(|s| *s >= want).unwrap_or(10.0 * ten)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1_000_000;

    fn run(t: &mut Tempo, start: Instant, from: u64, steps: u64, rate: u64, total: u64) -> (Instant, u64) {
        let (mut at, mut done) = (start, from);
        for _ in 0..steps {
            at += Duration::from_millis(100);
            done += rate / 10;
            t.add(at, done, total);
        }
        (at, done)
    }

    #[test]
    fn tempo_und_restzeit() {
        let (mut t, start) = (Tempo::default(), Instant::now());
        t.add(start, 0, 1000 * MB);
        assert_eq!(t.rate(start), None);
        let (at, done) = run(&mut t, start, 0, 50, 100 * MB, 1000 * MB);
        assert!((t.rate(at).unwrap() - 1e8).abs() < 1e3);
        assert!((t.left(at, 1000 * MB - done).unwrap() - 5.0).abs() < 0.01);
        // Nach einem Wechsel gilt nach drei Sekunden nur noch das neue Tempo
        let (at, _) = run(&mut t, at, done, 35, 20 * MB, 1000 * MB);
        assert!((t.rate(at).unwrap() - 2e7).abs() < 1e6);
    }

    #[test]
    fn stockt_und_faellt() {
        let (mut t, start) = (Tempo::default(), Instant::now());
        let (at, _) = run(&mut t, start, 0, 30, 100 * MB, 1000 * MB);
        let full = t.rate(at).unwrap();
        assert_eq!(t.rate(at + Duration::from_secs(1)), Some(full));
        assert!(t.rate(at + Duration::from_secs(9)).unwrap() < full / 3.0);
    }

    #[test]
    fn langsam_mit_seltenen_meldungen() {
        let (mut t, start) = (Tempo::default(), Instant::now());
        for i in 0..4 {
            t.add(start + Duration::from_secs(6 * i), 30 * MB * i, 1000 * MB);
        }
        assert!((t.rate(start + Duration::from_secs(18)).unwrap() - 5e6).abs() < 1.0);
    }

    #[test]
    fn pause_zaehlt_nicht() {
        let (mut t, start) = (Tempo::default(), Instant::now());
        let (at, done) = run(&mut t, start, 0, 30, 100 * MB, 1000 * MB);
        let points = t.history().len();
        t.rest();
        assert_eq!(t.rate(at), None);
        assert_eq!(t.history().len(), points);
        let (at, _) = run(&mut t, at + Duration::from_secs(600), done, 10, 100 * MB, 1000 * MB);
        assert!((t.rate(at).unwrap() - 1e8).abs() < 1e3);
        assert!(t.history().iter().all(|p| p.rate > 9.9e7));
    }

    #[test]
    fn verlauf_bleibt_klein_und_geht_bis_zum_ende() {
        let (mut t, start) = (Tempo::default(), Instant::now());
        run(&mut t, start, 0, 20_000, 10 * MB, 20_000 * MB);
        assert!(t.history().len() <= POINTS as usize && t.history().len() > 150, "{}", t.history().len());
        assert!(t.history().windows(2).all(|w| w[0].share < w[1].share));
        assert!(t.history().last().unwrap().share > 0.98);
        // Beginnt von vorn: alter Verlauf weg
        t.add(start + Duration::from_secs(9999), 5, 100);
        assert!(t.history().is_empty());
    }

    #[test]
    fn skala_in_stufen() {
        assert_eq!(scale(124e6), 160e6);
        assert_eq!(scale(0.0), 1.0);
        assert_eq!(scale(9e6), 16e6);
        assert!(scale(5e6) >= 5e6 * 1.15);
    }
}
