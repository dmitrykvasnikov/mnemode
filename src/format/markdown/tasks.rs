use super::{Markdown, NodeKind, TaskKind};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskCount {
    pub done: usize,
    pub total: usize,
}

impl TaskCount {
    fn add(&mut self, completed: bool) {
        self.total += 1;
        self.done += usize::from(completed);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskProgress {
    pub checklist: TaskCount,
    pub subtasks: TaskCount,
    /// Includes unfinished work below explicitly completed children.
    pub unfinished: bool,
}

impl TaskProgress {
    pub fn display(self) -> String {
        let TaskCount { done, total } = self.checklist;
        let subtasks = self.subtasks;
        let checklist = match (done * 100).checked_div(total) {
            Some(percent) => format!("{done}/{total} ({percent}%)"),
            None => "0/0".into(),
        };
        format!(
            "Steps {checklist} · Subtasks {}/{}",
            subtasks.done, subtasks.total
        )
    }
}

#[derive(Debug, Default)]
pub struct TaskWork {
    pub parent: Option<usize>,
    pub progress: TaskProgress,
}

pub(crate) struct ChecklistItem {
    pub owner: Option<usize>,
    pub completed: bool,
}

impl Markdown {
    /// Task hierarchy in the same order as the parsed task markers.
    pub fn task_work(&self) -> Vec<TaskWork> {
        if self.tasks.is_empty() {
            return Vec::new();
        }
        self.work_and_steps().0
    }

    /// The second result maps every local checkbox state byte to its owning task.
    pub(crate) fn work_and_steps(&self) -> (Vec<TaskWork>, HashMap<usize, ChecklistItem>) {
        let mut explicit_boxes = HashSet::new();
        let task_nodes: HashMap<_, _> = self
            .tasks
            .iter()
            .enumerate()
            .map(|(index, task)| {
                let node = match task.kind {
                    TaskKind::Section { heading } => self.headings[heading].node,
                    TaskKind::Standalone { item } => {
                        explicit_boxes.insert(task.marker.start);
                        item
                    }
                };
                (node, index)
            })
            .collect();

        let mut headings: HashMap<_, Vec<(u8, usize)>> = HashMap::new();
        let mut owners: Vec<Option<usize>> = Vec::with_capacity(self.nodes.len());
        let mut work: Vec<_> = (0..self.tasks.len()).map(|_| TaskWork::default()).collect();
        let mut steps = HashMap::new();
        for (index, node) in self.nodes.iter().enumerate() {
            let task = task_nodes.get(&index).copied();
            if let NodeKind::Heading(level) = node.kind {
                let stack = headings.entry(node.parent).or_default();
                while stack.last().is_some_and(|&(depth, _)| depth >= level) {
                    stack.pop();
                }
            }
            let owner = headings
                .get(&node.parent)
                .and_then(|stack| stack.last().map(|&(_, task)| task))
                .or_else(|| node.parent.and_then(|parent| owners[parent]));
            if let Some(task) = task {
                work[task].parent = owner;
                if let NodeKind::Heading(level) = node.kind {
                    headings.entry(node.parent).or_default().push((level, task));
                }
            }
            if let NodeKind::Checkbox(completed) = node.kind {
                // The parser range may include padding before the opening bracket.
                let byte = node.span.end - 2;
                if !explicit_boxes.contains(&byte) {
                    steps.insert(byte, ChecklistItem { owner, completed });
                    if let Some(owner) = owner {
                        work[owner].progress.checklist.add(completed);
                    }
                }
            }
            owners.push(task.or(owner));
        }
        for index in (0..work.len()).rev() {
            let progress = &mut work[index].progress;
            progress.unfinished |= progress.checklist.done < progress.checklist.total;
            let completed = self.tasks[index].completed;
            let unfinished = progress.unfinished || !completed;
            if let Some(parent) = work[index].parent {
                work[parent].progress.subtasks.add(completed);
                work[parent].progress.unfinished |= unfinished;
            }
        }
        (work, steps)
    }
}
