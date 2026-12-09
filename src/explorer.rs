//! Project tree shown in the sidebar.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use egui::{Sense, Ui, pos2, vec2};

use crate::app::Action;
use crate::fonts;
use crate::motion;
use crate::widgets::{self, Env, icon};

pub const ROW_H: f32 = 28.0;

pub struct Node {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub open: bool,
    pub kids: Option<Vec<Node>>,
}

fn hidden(name: &str, is_dir: bool) -> bool {
    if is_dir {
        matches!(
            name,
            "__pycache__"
                | ".git"
                | ".hg"
                | ".svn"
                | "node_modules"
                | ".mypy_cache"
                | ".pytest_cache"
                | ".ruff_cache"
                | ".idea"
                | ".vscode"
                | ".tox"
                | ".eggs"
                | ".DS_Store"
        ) || name.ends_with(".egg-info")
    } else {
        name == ".DS_Store"
            || name.ends_with(".pyc")
            || name.ends_with(".pyo")
            || name == "Thumbs.db"
    }
}

fn read_dir(path: &Path, open: &HashSet<PathBuf>) -> Vec<Node> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(path) else {
        return out;
    };
    for e in rd.flatten().take(4000) {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        let is_dir = p.is_dir();
        if hidden(&name, is_dir) {
            continue;
        }
        let is_open = is_dir && open.contains(&p);
        let kids = if is_open {
            Some(read_dir(&p, open))
        } else {
            None
        };
        out.push(Node {
            path: p,
            name,
            is_dir,
            open: is_open,
            kids,
        });
    }
    out.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    out
}

#[derive(Default)]
pub struct Explorer {
    pub root: Option<PathBuf>,
    pub nodes: Vec<Node>,
}

impl Explorer {
    pub fn set_root(&mut self, root: Option<PathBuf>) {
        self.root = root;
        self.nodes.clear();
        self.refresh();
    }

    fn open_set(nodes: &[Node], set: &mut HashSet<PathBuf>) {
        for n in nodes {
            if n.is_dir && n.open {
                set.insert(n.path.clone());
                if let Some(k) = &n.kids {
                    Self::open_set(k, set);
                }
            }
        }
    }

    /// Re-reads the tree from disk, keeping folders the user had expanded.
    pub fn refresh(&mut self) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let mut open = HashSet::new();
        Self::open_set(&self.nodes, &mut open);
        self.nodes = read_dir(&root, &open);
    }

    pub fn reveal(&mut self, path: &Path) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let mut open = HashSet::new();
        Self::open_set(&self.nodes, &mut open);
        let mut cur = path.parent();
        while let Some(dir) = cur {
            if dir == root || !dir.starts_with(&root) {
                break;
            }
            open.insert(dir.to_path_buf());
            cur = dir.parent();
        }
        self.nodes = read_dir(&root, &open);
    }

    pub fn show(&mut self, ui: &mut Ui, env: &Env, active: Option<&Path>, out: &mut Vec<Action>) {
        let root = self.root.clone();
        Self::rows(ui, env, &mut self.nodes, 0, active, out);
        // Blank area below the tree: context menu for the project root.
        let rest = ui.available_rect_before_wrap();
        if rest.height() > 4.0 {
            let resp = ui.allocate_rect(rest, Sense::click());
            if let (true, Some(root)) = (resp.secondary_clicked(), root) {
                let pos = resp.interact_pointer_pos().unwrap_or(rest.min);
                out.push(Action::ContextMenu {
                    pos,
                    path: root,
                    is_dir: true,
                });
            }
        }
    }

    fn rows(
        ui: &mut Ui,
        env: &Env,
        nodes: &mut [Node],
        depth: usize,
        active: Option<&Path>,
        out: &mut Vec<Action>,
    ) {
        let t = env.theme;
        for node in nodes.iter_mut() {
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
            let selected = !node.is_dir && active == Some(node.path.as_path());
            let resp = widgets::row(ui, env, rect, &node.path, 8.0, selected, Sense::click());
            if ui.is_rect_visible(rect) {
                let p = ui.painter();
                let x = rect.left() + 8.0 + depth as f32 * 14.0;
                let cy = rect.center().y;
                if node.is_dir {
                    let turn = motion::spring(
                        ui.ctx(),
                        ui.scope_id().with((&node.path, "turn")),
                        if node.open { 1.0 } else { 0.0 },
                        motion::SNAPPY,
                    );
                    icon::chevron(p, pos2(x + 5.0, cy), turn, t.label3);
                }
                let is_py = node.name.ends_with(".py");
                let color = if selected || node.is_dir || is_py {
                    t.label
                } else {
                    t.label2
                };
                widgets::label(
                    p,
                    pos2(x + 16.0, cy),
                    &node.name,
                    fonts::ui(13.0),
                    color,
                    rect.right() - (x + 16.0) - 8.0,
                );
            }
            if resp.clicked() {
                if node.is_dir {
                    node.open = !node.open;
                    if node.open && node.kids.is_none() {
                        node.kids = Some(read_dir(&node.path, &HashSet::new()));
                    }
                } else {
                    out.push(Action::OpenPath(node.path.clone()));
                }
            }
            if resp.secondary_clicked() {
                let pos = resp.interact_pointer_pos().unwrap_or(rect.left_bottom());
                out.push(Action::ContextMenu {
                    pos,
                    path: node.path.clone(),
                    is_dir: node.is_dir,
                });
            }
            if node.is_dir
                && node.open
                && let Some(kids) = node.kids.as_mut()
            {
                Self::rows(ui, env, kids, depth + 1, active, out);
            }
        }
    }
}

/// Flat list of project files for quick-open. Bounded so a huge tree cannot
/// stall the UI.
pub fn walk_files(root: &Path, limit: usize) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            let is_dir = p.is_dir();
            if hidden(&name, is_dir)
                || name.starts_with('.') && is_dir
                || matches!(name.as_str(), "venv" | "env" | "site-packages")
            {
                continue;
            }
            if is_dir {
                stack.push(p);
            } else {
                out.push(p);
                if out.len() >= limit {
                    return out;
                }
            }
        }
    }
    out.sort();
    out
}
