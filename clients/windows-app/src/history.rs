//! History: tasks by day, each executed line with its six clocks (See, Send,
//! Think, Act, App, Check, from `clock.report`), as on macOS (AppState's
//! TaskRecord and TaskBook). Kept in `%APPDATA%\Glidewise\history.json`,
//! the newest 300 tasks.

use std::path::Path;

use serde::{Deserialize, Serialize};

pub const MAX_TASKS: usize = 300;
pub const MAX_STEPS: usize = 200;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Step {
    pub id: String,
    pub line: String,
    pub ok: bool,
    pub via: String,
    pub error: Option<String>,
    pub see: Option<f64>,
    pub send: Option<f64>,
    pub think: Option<f64>,
    pub act: Option<f64>,
    pub app: Option<f64>,
    pub check: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Task {
    /// Unique per record (the brain numbers tasks from 1 in every session).
    pub id: String,
    /// "<brain session>/<task id>".
    pub run: String,
    pub title: String,
    pub state: String,
    /// Seconds since 1970.
    pub started: u64,
    pub ended: Option<u64>,
    pub mode: String,
    pub origin: Option<String>,
    pub notes: Vec<String>,
    pub said: Vec<String>,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct History {
    pub tasks: Vec<Task>,
    #[serde(skip)]
    serial: u64,
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn run_key(session: &str, task: &str) -> String {
    format!("{session}/{task}")
}

impl History {
    pub fn load(path: &Path) -> History {
        std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec(self).expect("history serializes"))?;
        std::fs::rename(&tmp, path)
    }

    /// A task update: a run first seen gets a new record, newest first.
    pub fn task(&mut self, session: &str, task_id: &str, state: &str, title: &str, mode: &str, origin: Option<&str>, notes: Vec<String>) {
        let key = run_key(session, task_id);
        let t = now();
        if let Some(r) = self.tasks.iter_mut().find(|r| r.run == key) {
            r.state = state.into();
            if !title.is_empty() {
                r.title = title.into();
            }
            if !notes.is_empty() {
                r.notes = notes;
            }
            if matches!(state, "done" | "stopped") && r.ended.is_none() {
                r.ended = Some(t);
            }
            return;
        }
        self.serial += 1;
        self.tasks.insert(
            0,
            Task {
                id: format!("{t}-{}-{}", self.serial, std::process::id()),
                run: key,
                title: title.into(),
                state: state.into(),
                started: t,
                ended: matches!(state, "done" | "stopped").then_some(t),
                mode: mode.into(),
                origin: origin.map(str::to_string),
                notes,
                ..Default::default()
            },
        );
        self.tasks.truncate(MAX_TASKS);
    }

    /// The session's active task, else its newest one.
    fn current(&mut self, session: &str) -> Option<&mut Task> {
        let prefix = format!("{session}/");
        let i = self
            .tasks
            .iter()
            .position(|r| r.run.starts_with(&prefix) && r.state == "active")
            .or_else(|| self.tasks.iter().position(|r| r.run.starts_with(&prefix)))?;
        self.tasks.get_mut(i)
    }

    /// A finished line lands on the session's active task.
    pub fn result(&mut self, session: &str, cmd_id: &str, line: &str, ok: bool, via: &str, error: Option<String>) {
        if let Some(r) = self.current(session)
            && r.steps.len() < MAX_STEPS
            && !r.steps.iter().any(|s| s.id == cmd_id)
        {
            r.steps.push(Step { id: cmd_id.into(), line: line.into(), ok, via: via.into(), error, ..Default::default() });
        }
    }

    pub fn said(&mut self, session: &str, text: &str) {
        if let Some(r) = self.current(session)
            && r.said.len() < 50
        {
            r.said.push(text.chars().take(2000).collect());
        }
    }

    /// The six clocks of a line (ms): obs, net, inf, disp, app, fb -> see, send, think, act, app, check.
    #[allow(clippy::too_many_arguments)]
    pub fn clock(&mut self, session: &str, cmd_id: &str, obs: Option<f64>, net: Option<f64>, inf: Option<f64>, disp: Option<f64>, app: Option<f64>, fb: Option<f64>) {
        let prefix = format!("{session}/");
        for r in self.tasks.iter_mut().filter(|r| r.run.starts_with(&prefix)) {
            if let Some(s) = r.steps.iter_mut().find(|s| s.id == cmd_id) {
                (s.see, s.send, s.think, s.act, s.app, s.check) = (obs, net, inf, disp, app, fb);
                return;
            }
        }
    }

    pub fn clear(&mut self) {
        self.tasks.clear();
    }
}

/// The task as plain text (History's Copy log).
pub fn log_text(t: &Task) -> String {
    let ms = |v: Option<f64>| v.map(|v| format!("{v:.0}")).unwrap_or_else(|| "-".into());
    let mut out = format!("{} [{}] mode={} started={}\n", t.title, t.state, t.mode, t.started);
    for n in &t.notes {
        out += &format!("  note: {n}\n");
    }
    for s in &t.steps {
        out += &format!(
            "  {} {} {}{}  see={} send={} think={} act={} app={} check={}\n",
            if s.ok { "ok " } else { "ERR" },
            s.id,
            s.line,
            s.error.as_deref().map(|e| format!(" ({e})")).unwrap_or_default(),
            ms(s.see), ms(s.send), ms(s.think), ms(s.act), ms(s.app), ms(s.check)
        );
    }
    for s in &t.said {
        out += &format!("  said: {s}\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_steps_and_clocks_land_on_the_right_task() {
        let mut h = History::default();
        h.task("s1", "1", "active", "open mail", "background", Some("user"), vec![]);
        h.result("s1", "c1", "click 1 2", true, "pid-events", None);
        h.result("s1", "c1", "click 1 2", true, "pid-events", None);
        h.clock("s1", "c1", Some(10.0), Some(5.0), Some(300.0), Some(2.0), Some(40.0), Some(80.0));
        h.said("s1", "Opened.");
        h.task("s1", "1", "done", "", "background", None, vec!["ok".into()]);
        // A new session numbers from 1 again: a new record.
        h.task("s2", "1", "active", "search", "dry-run", Some("user"), vec![]);
        assert_eq!(h.tasks.len(), 2);
        let old = &h.tasks[1];
        assert_eq!((old.title.as_str(), old.state.as_str(), old.steps.len()), ("open mail", "done", 1));
        assert_eq!(old.steps[0].think, Some(300.0));
        assert!(old.ended.is_some());
        assert!(log_text(old).contains("click 1 2") && log_text(old).contains("said: Opened."));
    }

    #[test]
    fn save_and_load() {
        let p = std::env::temp_dir().join(format!("ff-hist-{}.json", std::process::id()));
        let mut h = History::default();
        h.task("s", "1", "active", "t", "guide", None, vec![]);
        h.save(&p).unwrap();
        assert_eq!(History::load(&p).tasks, h.tasks);
        let _ = std::fs::remove_file(p);
    }
}
