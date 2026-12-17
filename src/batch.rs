//! A queue of jobs, run one at a time (ffmpeg already uses every core).
//! Both windows own one and redraw when it changes.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::Context;

use crate::job::{self, Job, Update};

#[derive(Clone, Debug)]
pub enum State {
    Waiting,
    Running(Option<f32>),
    Done(PathBuf),
    Failed(String),
}

pub struct Task {
    pub input: PathBuf,
    pub action: Job,
    pub state: State,
    /// The result's name, if the user gave one.
    pub name: Option<String>,
    /// Where a sent file can be seen.
    pub link: Option<String>,
    /// What it's doing, while that's more than its label (Update::Note).
    pub note: Option<String>,
    stop: Option<Arc<AtomicBool>>,
}

impl Task {
    pub fn progress(&self) -> f32 {
        match &self.state {
            State::Waiting => 0.0,
            State::Running(p) => p.unwrap_or(0.5),
            State::Done(_) | State::Failed(_) => 1.0,
        }
    }

    pub fn finished(&self) -> bool {
        matches!(self.state, State::Done(_) | State::Failed(_))
    }
}

#[derive(Default)]
pub struct Batch {
    pub tasks: Vec<Task>,
    /// Tasks before this one belong to earlier runs; the bubble's fill counts
    /// from here.
    pub run_start: usize,
}

impl Batch {
    pub fn add(&mut self, input: PathBuf, action: Job, cx: &mut Context<Self>) {
        self.add_named(input, action, None, cx);
    }

    pub fn add_named(&mut self, input: PathBuf, action: Job, name: Option<String>, cx: &mut Context<Self>) {
        if self.idle() {
            self.run_start = self.tasks.len();
        }
        self.tasks.push(Task { input, action, state: State::Waiting, name, link: None, note: None, stop: None });
        self.pump(cx);
        cx.notify();
    }

    /// Stops task `i`: a waiting one never starts; a running one is told to
    /// stop (its ffmpeg is killed and its half-made file removed).
    pub fn stop(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(task) = self.tasks.get_mut(i) else { return };
        match task.state {
            State::Waiting => task.state = State::Failed(job::STOPPED.into()),
            State::Running(_) => {
                if let Some(flag) = &task.stop {
                    flag.store(true, Ordering::Relaxed);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    /// Nothing running or waiting.
    pub fn idle(&self) -> bool {
        self.tasks.iter().all(Task::finished)
    }

    /// This run's progress, 0..1.
    pub fn progress(&self) -> f32 {
        let run = &self.tasks[self.run_start.min(self.tasks.len())..];
        if run.is_empty() {
            return 0.0;
        }
        run.iter().map(Task::progress).sum::<f32>() / run.len() as f32
    }

    pub fn run(&self) -> &[Task] {
        &self.tasks[self.run_start.min(self.tasks.len())..]
    }

    /// Any task in this run whose progress can't be known (an upload).
    pub fn uncertain(&self) -> bool {
        self.run().iter().any(|t| matches!(t.state, State::Running(None)))
    }

    fn pump(&mut self, cx: &mut Context<Self>) {
        if self.tasks.iter().any(|t| matches!(t.state, State::Running(_))) {
            return;
        }
        let Some(i) = self.tasks.iter().position(|t| matches!(t.state, State::Waiting)) else { return };
        let task = &mut self.tasks[i];
        task.state = State::Running(match &task.action {
            Job::Make(_) | Job::Join(_) => Some(0.0),
            Job::Send(s) => s.first.as_ref().map(|_| 0.0),
        });
        let (rx, stop) = job::spawn_named(task.input.clone(), task.action.clone(), task.name.clone());
        task.stop = Some(stop);
        cx.spawn(async move |this, cx| {
            while let Ok(update) = rx.recv().await {
                if this.update(cx, |b, cx| b.on_update(i, update, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn on_update(&mut self, i: usize, update: Update, cx: &mut Context<Self>) {
        let Some(task) = self.tasks.get_mut(i) else { return };
        match update {
            Update::Progress(p) => {
                if let State::Running(_) = task.state {
                    task.state = State::Running(p);
                }
            }
            Update::Link(link) => {
                // Ready to paste.
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(link.clone()));
                task.link = Some(link);
            }
            Update::Note(note) => task.note = Some(note),
            Update::Done(result) => {
                task.note = None;
                task.state = match result {
                    Ok(out) => State::Done(out),
                    Err(e) => State::Failed(e),
                };
                self.pump(cx);
            }
        }
        cx.notify();
    }
}
