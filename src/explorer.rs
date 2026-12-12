//! Project tree shown in the sidebar.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use egui::{Sense, Ui, pos2, vec2};

use crate::app::Action;
use crate::fonts;
use crate::kind::{Kind, is_dot};
use crate::motion;
use crate::widgets::{self, Env, icon};

pub const ROW_H: f32 = 28.0;
/// How far each level of the tree is set in from the one above.
const INDENT: f32 = 14.0;

/// One of the lines that join a folder to its entries, as seen from a row
/// further down the tree.
struct Branch {
    /// Whether the line carries on below this row to a later entry.
    more: bool,
    /// Whether it belongs to the folder of the file being edited.
    lit: bool,
}

/// Where the line under a folder at `level` runs: beneath its chevron, on a
/// half pixel so that a one-point line stays sharp.
fn guide_x(left: f32, level: usize) -> f32 {
    (left + 8.0 + level as f32 * INDENT + 5.0).floor() + 0.5
}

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
    sort(&mut out);
    out
}

/// Whether `path` is somewhere inside `folder`, going by where each really
/// is, so that a symbolic link or a `..` in either does not hide it.
pub fn contains(folder: &Path, path: &Path) -> bool {
    real(path).starts_with(real(folder))
}

/// Where a path really is. A file that does not exist yet is placed by the
/// folder it would be in.
fn real(path: &Path) -> PathBuf {
    std::fs::canonicalize(path)
        .ok()
        .or_else(|| {
            let folder = std::fs::canonicalize(path.parent()?).ok()?;
            Some(folder.join(path.file_name()?))
        })
        .unwrap_or_else(|| path.to_path_buf())
}

/// Orders one folder's entries for the sidebar.
fn sort(nodes: &mut [Node]) {
    nodes.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| is_dot(&a.name).cmp(&is_dot(&b.name)))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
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
        Self::rows(ui, env, &mut self.nodes, 0, &mut Vec::new(), active, out);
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

    /// Draws one folder's entries and, below each open folder, its own.
    ///
    /// `trail` describes the folders above this one, outermost first, leaving
    /// out the top level: one [`Branch`] for each line that passes these rows
    /// on its way down to a later entry.
    fn rows(
        ui: &mut Ui,
        env: &Env,
        nodes: &mut [Node],
        depth: usize,
        trail: &mut Vec<Branch>,
        active: Option<&Path>,
        out: &mut Vec<Action>,
    ) {
        let t = env.theme;
        let active_dir = active.and_then(Path::parent);
        let count = nodes.len();
        for (i, node) in nodes.iter_mut().enumerate() {
            let last = i + 1 == count;
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
            let selected = !node.is_dir && active == Some(node.path.as_path());
            // The line this row hangs from is lit when the row sits beside
            // the file being edited, so the eye finds that folder at once.
            let lit = active_dir.is_some() && node.path.parent() == active_dir;
            let resp = widgets::row(ui, env, rect, &node.path, 8.0, selected, Sense::click());
            if ui.is_rect_visible(rect) {
                let p = ui.painter();
                let x = rect.left() + 8.0 + depth as f32 * INDENT;
                let cy = rect.center().y;
                // Rows are a point apart; lines bridge that gap.
                let top = rect.top() - ui.spacing().item_spacing.y;
                let stroke = |lit: bool| {
                    let color = if lit {
                        t.accent.gamma_multiply(0.8)
                    } else {
                        t.label4
                    };
                    egui::Stroke::new(1.0_f32, color)
                };
                // Lines of the folders further out, passing straight through.
                for (level, branch) in trail.iter().enumerate() {
                    if branch.more {
                        let gx = guide_x(rect.left(), level);
                        p.line_segment(
                            [pos2(gx, top), pos2(gx, rect.bottom())],
                            stroke(branch.lit),
                        );
                    }
                }
                // This row's own branch: down from the folder above, then
                // across to the row. It runs on down unless this is the last.
                if depth > 0 {
                    let gx = guide_x(rect.left(), depth - 1);
                    let end = if last { cy } else { rect.bottom() };
                    let reach = if node.is_dir { x - 1.0 } else { x + 11.0 };
                    p.line_segment([pos2(gx, top), pos2(gx, end)], stroke(lit));
                    p.line_segment([pos2(gx, cy), pos2(reach, cy)], stroke(lit));
                }

                let kind = Kind::of(&node.name, node.is_dir);
                let dot = is_dot(&node.name);
                let tint = t.kind(kind).gamma_multiply(if dot { 0.55 } else { 1.0 });
                if node.is_dir {
                    let turn = motion::spring(
                        ui.ctx(),
                        ui.scope_id().with((&node.path, "turn")),
                        if node.open { 1.0 } else { 0.0 },
                        motion::SNAPPY,
                    );
                    icon::chevron(p, pos2(x + 5.0, cy), turn, t.label3);
                    icon::folder(p, pos2(x + 21.0, cy), node.open, tint);
                } else {
                    icon::file(p, pos2(x + 21.0, cy), kind, tint);
                }
                let color = if selected {
                    t.label
                } else if dot {
                    t.label3
                } else if node.is_dir || kind == Kind::Python {
                    t.label
                } else {
                    t.label2
                };
                widgets::label(
                    p,
                    pos2(x + 33.0, cy),
                    &node.name,
                    fonts::ui(13.0),
                    color,
                    rect.right() - (x + 33.0) - 8.0,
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
                // The top level hangs from nothing, so it adds no line.
                if depth > 0 {
                    trail.push(Branch { more: !last, lit });
                }
                Self::rows(ui, env, kids, depth + 1, trail, active, out);
                if depth > 0 {
                    trail.pop();
                }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn node(name: &str, is_dir: bool) -> Node {
        Node {
            path: PathBuf::from(name),
            name: name.to_string(),
            is_dir,
            open: false,
            kids: None,
        }
    }

    #[test]
    fn a_path_is_inside_a_folder_by_where_it_really_is() {
        let base = std::env::temp_dir().join(format!("pyforge-contains-{}", std::process::id()));
        let project = base.join("project");
        std::fs::create_dir_all(project.join("src")).unwrap();
        std::fs::create_dir_all(base.join("project-two")).unwrap();
        std::fs::write(project.join("src").join("main.py"), "").unwrap();
        std::fs::write(base.join("notes.md"), "").unwrap();
        std::fs::write(base.join("project-two").join("a.py"), "").unwrap();

        assert!(contains(&project, &project.join("src").join("main.py")));
        assert!(contains(&project, &project.join("src")));
        // Reached by a roundabout route, it is still the same place.
        assert!(contains(
            &project,
            &project.join("src").join("..").join("src").join("main.py")
        ));
        assert!(contains(
            &base.join("project").join("src").join(".."),
            &project.join("src").join("main.py")
        ));
        // A file that does not exist yet, but would be inside.
        assert!(contains(&project, &project.join("new.py")));

        assert!(!contains(&project, &base.join("notes.md")));
        assert!(!contains(&project, &base));
        // A folder whose name merely starts the same is a different folder.
        assert!(!contains(&project, &base.join("project-two").join("a.py")));
        assert!(!contains(&project, &project.join("..").join("notes.md")));
    }

    #[test]
    fn folders_come_first_and_dot_names_last_in_each_group() {
        let mut nodes = vec![
            node("zeta.py", false),
            node(".env", false),
            node("tests", true),
            node(".venv", true),
            node("Alpha.py", false),
            node("bolna", true),
            node(".gitignore", false),
        ];
        sort(&mut nodes);
        let names: Vec<&str> = nodes.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "bolna",
                "tests",
                ".venv",
                "Alpha.py",
                "zeta.py",
                ".env",
                ".gitignore"
            ]
        );
    }
}
