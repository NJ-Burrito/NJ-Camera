//! The slow effect notice: when pictures take longer than the webcam's rate allows for five
//! seconds, what is worn is timed by leaving one out at a time. Nothing is ever taken off here.

use super::Slow;
use std::collections::HashSet;
use std::path::PathBuf;

/// Samples in a row, one a second, over the time a picture may take.
const OVER: u32 = 5;
/// Pictures drawn of each variant; the first is thrown away, it loads the art.
const ROUNDS: usize = 4;
/// The least saving worth naming.
const WORTH: f32 = 0.2;

struct Probe {
    ids: Vec<String>,
    /// Times of each variant: everything worn, then without each.
    times: Vec<Vec<f32>>,
}

#[derive(Default)]
pub struct Watch {
    over: u32,
    probe: Option<Probe>,
    /// What was said, and on which day ("" is the busy notice).
    told: HashSet<(String, [u16; 3])>,
    /// Where that is kept for the next start; `None` keeps it only while the app runs.
    file: Option<PathBuf>,
}

impl Watch {
    /// With what an earlier run of the app already said.
    pub fn remembering(file: Option<PathBuf>) -> Self {
        let text = file
            .as_ref()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .unwrap_or_default();
        let told = text
            .lines()
            .filter_map(|line| {
                let mut words = line.splitn(4, ' ');
                let mut number = || words.next()?.parse().ok();
                let day = [number()?, number()?, number()?];
                Some((words.next()?.to_owned(), day))
            })
            .collect();
        Self {
            told,
            file,
            ..Self::default()
        }
    }

    /// Keeps only `day`: older lines can no longer matter.
    fn remember(&mut self, day: [u16; 3]) {
        self.told.retain(|(_, on)| *on == day);
        let Some(file) = &self.file else { return };
        let lines: String = self
            .told
            .iter()
            .map(|(id, [y, m, d])| format!("{y} {m} {d} {id}\n"))
            .collect();
        // Not kept: the worst is one notice more after a restart.
        let kept = file
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(file, lines));
        if let Err(e) = kept {
            eprintln!("The slow effect notice was not remembered: {e}");
        }
    }

    /// One picture's time against what the rate allows; `worn` are the effects on now.
    pub fn sample(&mut self, ms: f32, allowed: f32, worn: &[String]) {
        if self.probe.as_ref().is_some_and(|p| p.ids != worn) {
            // Something else is worn now: what was timed says nothing about it.
            (self.probe, self.over) = (None, 0);
        }
        if self.probe.is_some() {
            return;
        }
        self.over = if ms > allowed { self.over + 1 } else { 0 };
        if self.over >= OVER {
            self.probe = Some(Probe {
                ids: worn.to_vec(),
                times: vec![Vec::new(); worn.len() + 1],
            });
        }
    }

    /// The variant to draw and time next: the effect to leave out, or `None` for none.
    pub fn next(&self) -> Option<Option<String>> {
        let p = self.probe.as_ref()?;
        let at = (0..p.times.len()).min_by_key(|i| p.times[*i].len())?;
        Some((at > 0).then(|| p.ids[at - 1].clone()))
    }

    /// The time the variant from [`Watch::next`] took. The notice, once all are timed.
    pub fn timed(&mut self, ms: f32, day: [u16; 3]) -> Option<Slow> {
        let p = self.probe.as_mut()?;
        let at = (0..p.times.len()).min_by_key(|i| p.times[*i].len())?;
        p.times[at].push(ms);
        if p.times.iter().any(|t| t.len() < ROUNDS) {
            return None;
        }
        let p = self.probe.take()?;
        self.over = 0;
        let mut middle = p.times.into_iter().map(|mut t| {
            t.remove(0);
            t.sort_by(f32::total_cmp);
            t[t.len() / 2]
        });
        let all = middle.next()?.max(0.001);
        let best = p
            .ids
            .into_iter()
            .zip(middle)
            .map(|(id, without)| (id, (all - without) / all))
            .max_by(|a, b| a.1.total_cmp(&b.1));
        let (effect, saves) = match best {
            Some((id, saves)) if saves >= WORTH => (Some(id), saves),
            other => (None, other.map_or(0.0, |o| o.1.max(0.0))),
        };
        if !self.told.insert((effect.clone().unwrap_or_default(), day)) {
            return None;
        }
        self.remember(day);
        Some(Slow { effect, saves })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: [u16; 3] = [2026, 12, 25];

    fn worn() -> Vec<String> {
        vec!["hat".into(), "bloom".into()]
    }

    /// Times every variant; `cost` is what each effect adds to 10 ms.
    fn run(watch: &mut Watch, cost: [f32; 2], day: [u16; 3]) -> Option<Slow> {
        for _ in 0..OVER {
            watch.sample(50.0, 33.0, &worn());
        }
        let mut said = None;
        while let Some(without) = watch.next() {
            let mut ms = 10.0 + cost[0] + cost[1];
            if let Some(id) = without {
                ms -= cost[usize::from(id == "bloom")];
            }
            said = watch.timed(ms, day);
        }
        said
    }

    #[test]
    fn the_effect_that_saves_most_is_named_once_a_day() {
        let mut watch = Watch::default();
        let said = run(&mut watch, [2.0, 28.0], DAY).unwrap();
        assert_eq!(said.effect.as_deref(), Some("bloom"));
        assert!((said.saves - 0.7).abs() < 0.01);
        assert_eq!(run(&mut watch, [2.0, 28.0], DAY), None);
        assert!(run(&mut watch, [2.0, 28.0], [2026, 12, 26]).is_some());
    }

    #[test]
    fn what_was_said_today_is_not_said_again_after_a_restart() {
        let file = std::env::temp_dir().join("oc-slow-told.txt");
        std::fs::write(&file, "").unwrap();
        for (cost, what) in [([2.0, 28.0], Some("bloom")), ([1.0, 1.0], None)] {
            let mut first = Watch::remembering(Some(file.clone()));
            assert_eq!(run(&mut first, cost, DAY).unwrap().effect.as_deref(), what);
            let mut next = Watch::remembering(Some(file.clone()));
            assert_eq!(run(&mut next, cost, DAY), None, "{what:?}");
        }
        let mut tomorrow = Watch::remembering(Some(file));
        assert!(run(&mut tomorrow, [2.0, 28.0], [2026, 12, 26]).is_some());
    }

    #[test]
    fn nothing_is_blamed_under_a_fifth_and_four_slow_seconds_are_not_five() {
        let mut watch = Watch::default();
        let said = run(&mut watch, [1.0, 1.0], DAY).unwrap();
        assert_eq!(said.effect, None);
        let mut watch = Watch::default();
        for ms in [50.0, 50.0, 50.0, 50.0, 20.0, 50.0] {
            watch.sample(ms, 33.0, &worn());
        }
        assert_eq!(watch.next(), None);
    }
}
