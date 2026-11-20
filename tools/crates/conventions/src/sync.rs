//! Clone or update the conventions, link rules and skills, print an index.
//!
//! Runs at the start of every agent session, so it must be fast: updates
//! run in the background and take effect in the next session. With
//! directories of the checkout as sources (a monorepo that holds the
//! conventions), nothing is cloned or updated: the links point into the
//! current workspace's own copy. Each layer comes from the first source
//! that has it, so a repository can hold its own layers next to a copy of
//! the shared ones.
//!
//! Nothing is parsed. Directories are linked where agents look for them:
//! `<layer>/rules/` to `.claude/rules/conventions-<layer>` (Claude Code reads
//! the `paths:` frontmatter itself), `<layer>/skills/<name>/` to
//! `.claude/skills/<name>` and `.agents/skills/<name>`.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::os::unix::fs::symlink;
use std::os::unix::process::CommandExt as _;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

use crate::repo::Workspace;

pub(crate) const SOURCE_DIR: &str = ".conventions";
const UPDATE_INTERVAL: Duration = Duration::from_secs(3600);
/// Where skills are linked: Claude Code, and the shared Agent Skills
/// location read by several other agents.
const SKILL_DIRS: [&str; 2] = [".claude/skills", ".agents/skills"];
const RULES_DIR: &str = ".claude/rules";
/// Where agents put their workspaces and worktrees (rule `jj-workspaces`)
/// and a workspace's working files (rule `scratch-files`). Ignored at once
/// through the shared exclude file; the repository's `.gitignore` should
/// list them too (rule `text-files`).
const AGENT_DIRS: [&str; 3] = [".worktrees", ".claude/worktrees", ".scratch"];

/// Where the conventions come from.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Origin<'a> {
    /// A repository, cloned to `.conventions` of the default workspace and
    /// updated in the background.
    Url(&'a str),
    /// Directories of the checkout, relative to the workspace root, in the
    /// order a layer is looked up in.
    Dirs(&'a [PathBuf]),
}

/// Links the conventions into `project`: the root of a workspace or a
/// directory in it.
pub(crate) fn run(
    project: &Path,
    origin: Origin<'_>,
    layers: &[String],
    claude: bool,
) -> io::Result<String> {
    let ws = Workspace::find(project)?;
    let project = project.canonicalize()?;
    // The project's path in the workspace, empty at its root.
    let rel = project
        .strip_prefix(&ws.root)
        .map_err(io::Error::other)?
        .to_path_buf();
    let clone_dir = ws.main_root.join(SOURCE_DIR);

    // Ignore before creating anything, so jj never snapshots our files.
    let mut excludes = Excludes::load(ws.exclude_file())?;
    if let Origin::Url(_) = origin {
        excludes.add(&format!("/{SOURCE_DIR}"));
    }
    for dir in AGENT_DIRS {
        excludes.add(&format!("/{dir}/"));
    }
    excludes.save()?;

    let sources = resolve(origin, &ws, &rel, &clone_dir)?;
    let described = describe(origin, &sources);

    let mut found = Found {
        unignored: unignored_agent_dirs(&ws.root)?,
        ..Found::default()
    };
    let mut links = Vec::new();
    for layer in layers {
        let Some(dir) = sources
            .iter()
            .map(|(source, _)| source.join(layer))
            .find(|dir| dir.is_dir())
        else {
            eprintln!("conventions: unknown layer '{layer}'");
            continue;
        };
        found.layers.push(layer.clone());
        let rules = dir.join("rules");
        if rules.is_dir() {
            links.push(Link::new(
                format!("{RULES_DIR}/conventions-{layer}"),
                rules.clone(),
            ));
            found.rules.extend(markdown_files(&rules)?);
        }
        for skill in skill_dirs(&dir.join("skills"))? {
            let name = file_name(&skill);
            for base in SKILL_DIRS {
                links.push(Link::new(format!("{base}/{name}"), skill.clone()));
            }
            found.skills.push(skill.join("SKILL.md"));
        }
    }

    // Our links of earlier runs, also into a source dropped since: their
    // paths are in the excludes, and they point at a layer's rules or a
    // skill in this workspace.
    let previous: BTreeSet<PathBuf> = excludes
        .lines
        .iter()
        .filter_map(|l| l.strip_prefix('/'))
        .map(|l| ws.root.join(l))
        .filter(|path| fs::read_link(path).is_ok_and(|t| is_layer_link(&ws.root, &t)))
        .collect();
    for link in &links {
        excludes.add(&format!("/{}", rel.join(&link.path).display()));
    }
    excludes.save()?;
    // Links into the clone are ours also with a local source: they are
    // replaced when a project switches to it.
    let mut owned: Vec<PathBuf> = sources.iter().map(|(source, _)| source.clone()).collect();
    owned.push(clone_dir);
    let (all_existed, removed) = apply_links(&project, &owned, &previous, &links)?;
    for path in removed {
        if let Ok(path) = path.strip_prefix(&ws.root) {
            excludes.remove(&format!("/{}", path.display()));
        }
    }
    excludes.save()?;

    let show = |path: &Path| {
        sources
            .iter()
            .find_map(|(source, label)| {
                let rest = path.strip_prefix(source).ok()?;
                Some(label.join(rest).display().to_string())
            })
            .unwrap_or_else(|| path.display().to_string())
    };
    Ok(render(&found, &described, claude && all_existed, show))
}

/// The sources of `origin`, each with its path as shown: relative to the
/// project at `rel` of the workspace `ws`.
fn resolve(
    origin: Origin<'_>,
    ws: &Workspace,
    rel: &Path,
    clone_dir: &Path,
) -> io::Result<Vec<(PathBuf, PathBuf)>> {
    let sources: Vec<(PathBuf, PathBuf)> = match origin {
        Origin::Url(url) => {
            if clone_dir.exists() {
                update_in_background(clone_dir);
            } else {
                clone(url, clone_dir)?;
            }
            if ws.root != ws.main_root {
                ensure_symlink(&ws.root.join(SOURCE_DIR), clone_dir)?;
            }
            vec![(clone_dir.to_path_buf(), PathBuf::from(SOURCE_DIR))]
        }
        Origin::Dirs(dirs) => dirs
            .iter()
            .map(|dir| Ok((local_source(&ws.root, dir)?, dir.clone())))
            .collect::<io::Result<_>>()?,
    };
    let up: PathBuf = rel.components().map(|_| Path::new("..")).collect();
    Ok(sources
        .into_iter()
        .map(|(source, label)| (source, up.join(label)))
        .collect())
}

/// Where the conventions are, for the output.
fn describe(origin: Origin<'_>, sources: &[(PathBuf, PathBuf)]) -> String {
    match origin {
        Origin::Url(_) => format!(
            "`{}/`, a git clone that is not committed to this project",
            sources[0].1.display()
        ),
        Origin::Dirs(_) => {
            let dirs: Vec<String> = sources
                .iter()
                .map(|(_, label)| format!("`{}/`", label.display()))
                .collect();
            let (what, there) = if dirs.len() == 1 {
                ("a directory", "there")
            } else {
                ("directories", "in the layer's directory")
            };
            format!(
                "{}, {what} of this checkout: edit the conventions {there}",
                dirs.join(", ")
            )
        }
    }
}

/// The local source `dir` of the workspace at `root`. Relative and without
/// `..`, so that the same argument works in every workspace.
fn local_source(root: &Path, dir: &Path) -> io::Result<PathBuf> {
    let plain = dir
        .components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
    if !plain || dir.as_os_str().is_empty() {
        return Err(io::Error::other(format!(
            "--source {}: expected a path relative to the workspace root",
            dir.display()
        )));
    }
    let source = root.join(dir);
    if !source.is_dir() {
        return Err(io::Error::other(format!(
            "--source {}: no such directory in {}",
            dir.display(),
            root.display()
        )));
    }
    Ok(source)
}

#[derive(Default)]
struct Found {
    layers: Vec<String>,
    rules: Vec<PathBuf>,
    skills: Vec<PathBuf>,
    /// Entries of `AGENT_DIRS` that `.gitignore` does not list.
    unignored: Vec<&'static str>,
}

/// The agents' directories that the root `.gitignore` does not list, in
/// any of the usual spellings.
fn unignored_agent_dirs(root: &Path) -> io::Result<Vec<&'static str>> {
    let text = match fs::read_to_string(root.join(".gitignore")) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    let listed: BTreeSet<&str> = text
        .lines()
        .map(|l| l.trim().trim_start_matches('/').trim_end_matches('/'))
        .collect();
    Ok(AGENT_DIRS
        .into_iter()
        .filter(|dir| !listed.contains(dir) && !listed.contains(format!("**/{dir}").as_str()))
        .collect())
}

fn gitignore_note(found: &Found) -> String {
    if found.unignored.is_empty() {
        return String::new();
    }
    let entries: Vec<String> = found.unignored.iter().map(|d| format!("`{d}/`")).collect();
    format!(
        "\nThis repository's .gitignore lacks {}: add them (rule text-files). \
         Until then they are ignored only locally (.git/info/exclude).\n",
        entries.join(" and ")
    )
}

/// `source` describes where the conventions are, e.g. "`.conventions/`, a
/// git clone that is not committed to this project".
fn render(
    found: &Found,
    source: &str,
    loaded_natively: bool,
    show: impl Fn(&Path) -> String,
) -> String {
    let mut out = String::new();
    let layers = found.layers.join(" ");
    if loaded_natively {
        let _ = writeln!(
            out,
            "Shared conventions (layers: {layers}) are linked into .claude/rules and \
             .claude/skills from {source}. To change a convention, use the \
             extend-conventions skill."
        );
        out.push_str(&gitignore_note(found));
        return out;
    }
    let _ = writeln!(
        out,
        "# Shared conventions\n\n\
         Layers: {layers}. Source: {source}.\n\
         The project's own instructions win where they disagree.\n\
         To change a convention, use the extend-conventions skill."
    );
    if !found.rules.is_empty() {
        let _ = writeln!(
            out,
            "\n## Rules\n\n\
             Read these files now. A rule with `paths:` frontmatter applies only when\n\
             working on matching files.\n"
        );
        for rule in &found.rules {
            let _ = writeln!(out, "- {}", show(rule));
        }
    }
    if !found.skills.is_empty() {
        let _ = writeln!(
            out,
            "\n## Skills\n\nRead a SKILL.md when the task matches it.\n"
        );
        for skill in &found.skills {
            let _ = writeln!(out, "- {}", show(skill));
        }
    }
    out.push_str(&gitignore_note(found));
    out
}

struct Link {
    /// Relative to the workspace root.
    path: String,
    target: PathBuf,
}

impl Link {
    fn new(path: String, target: PathBuf) -> Link {
        Link { path, target }
    }
}

/// Creates missing links and removes our links (those pointing into one of
/// `owned`) that are no longer wanted. Returns whether all wanted links
/// already existed.
/// Links `links` under `root`, and removes the other links under the link
/// directories that are ours: pointing into `owned` or linked before
/// (`previous`). Returns whether all links existed already, and the links
/// it removed.
fn apply_links(
    root: &Path,
    owned: &[PathBuf],
    previous: &BTreeSet<PathBuf>,
    links: &[Link],
) -> io::Result<(bool, Vec<PathBuf>)> {
    let mut removed = Vec::new();
    let wanted: BTreeSet<PathBuf> = links.iter().map(|l| root.join(&l.path)).collect();
    for dir in SKILL_DIRS.iter().chain([&RULES_DIR]) {
        let Ok(entries) = fs::read_dir(root.join(dir)) else {
            continue;
        };
        for entry in entries {
            let path = entry?.path();
            let ours = points_into(&path, owned) || previous.contains(&path);
            if !wanted.contains(&path) && ours {
                fs::remove_file(&path)?;
                removed.push(path);
            }
        }
    }

    let mut all_existed = true;
    for link in links {
        let path = root.join(&link.path);
        match fs::read_link(&path) {
            Ok(target) if target == link.target => continue,
            Ok(target)
                if owned.iter().any(|o| target.starts_with(o)) || previous.contains(&path) =>
            {
                fs::remove_file(&path)?;
            }
            Err(_) if !path.exists() => {}
            _ => {
                eprintln!("conventions: {} exists, not linking", link.path);
                continue;
            }
        }
        all_existed = false;
        fs::create_dir_all(path.parent().expect("link has a parent"))?;
        symlink(&link.target, &path)?;
    }
    Ok((all_existed, removed))
}

/// Whether `target` is where this tool links to in the workspace at `root`:
/// `<source>/<layer>/rules` or `<source>/<layer>/skills/<name>`.
fn is_layer_link(root: &Path, target: &Path) -> bool {
    let Ok(rel) = target.strip_prefix(root) else {
        return false;
    };
    let names: Vec<_> = rel.components().map(Component::as_os_str).collect();
    let rules = matches!(names.as_slice(), [.., _layer, last] if *last == "rules");
    let skill = matches!(names.as_slice(), [.., _layer, kind, _skill] if *kind == "skills");
    rules || skill
}

fn points_into(path: &Path, owned: &[PathBuf]) -> bool {
    fs::read_link(path).is_ok_and(|target| owned.iter().any(|o| target.starts_with(o)))
}

fn ensure_symlink(path: &Path, target: &Path) -> io::Result<()> {
    match fs::read_link(path) {
        Ok(existing) if existing == target => Ok(()),
        Ok(_) => {
            fs::remove_file(path)?;
            symlink(target, path)
        }
        Err(_) if path.exists() => Ok(()), // a real directory: leave it alone
        Err(_) => symlink(target, path),
    }
}

fn markdown_files(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir)? {
            let path = entry?.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "md") {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

fn skill_dirs(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Ok(Vec::new());
    };
    let mut skills = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if path.join("SKILL.md").is_file() {
            skills.push(path);
        }
    }
    skills.sort();
    Ok(skills)
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn clone(url: &str, dest: &Path) -> io::Result<()> {
    let status = Command::new("git")
        .args(["clone", "-q", url])
        .arg(dest)
        .status()?;
    if !status.success() {
        return Err(io::Error::other(format!("could not clone {url}")));
    }
    // Counts as fresh: no update needed right away.
    fs::write(dest.join(".git").join("FETCH_HEAD"), "")
}

/// Starts `git pull --ff-only` in the background if the last fetch is older
/// than the interval, the clone is on its default branch and not edited.
fn update_in_background(source: &Path) {
    let fetch_head = source.join(".git").join("FETCH_HEAD");
    let age = fs::metadata(&fetch_head)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok());
    match age {
        Some(age) if age < UPDATE_INTERVAL => return,
        Some(_) => {}
        None => {
            let _ = fs::write(&fetch_head, "");
            return;
        }
    }
    let git = |args: &[&str]| {
        Command::new("git")
            .arg("-C")
            .arg(source)
            .args(args)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    let branch = git(&["symbolic-ref", "--short", "-q", "HEAD"]);
    let default = git(&["symbolic-ref", "--short", "-q", "refs/remotes/origin/HEAD"]).map_or_else(
        || "main".into(),
        |d| d.trim_start_matches("origin/").to_string(),
    );
    if branch.as_deref() != Some(default.as_str())
        || git(&["status", "--porcelain"]) != Some(String::new())
    {
        return;
    }
    let _ = Command::new("git")
        .arg("-C")
        .arg(source)
        .args([
            "-c",
            "http.lowSpeedLimit=1000",
            "-c",
            "http.lowSpeedTime=10",
        ])
        .args(["pull", "-q", "--ff-only"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn();
}

/// Lines of the shared `info/exclude` file (local, never committed). Git and
/// jj both honor it, in every workspace.
pub(crate) struct Excludes {
    path: PathBuf,
    lines: Vec<String>,
    changed: bool,
}

impl Excludes {
    pub(crate) fn load(path: PathBuf) -> io::Result<Excludes> {
        let lines = match fs::read_to_string(&path) {
            Ok(text) => text.lines().map(str::to_string).collect(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e),
        };
        Ok(Excludes {
            path,
            lines,
            changed: false,
        })
    }

    pub(crate) fn add(&mut self, line: &str) {
        if !self.lines.iter().any(|l| l == line) {
            self.lines.push(line.to_string());
            self.changed = true;
        }
    }

    pub(crate) fn remove(&mut self, line: &str) {
        let before = self.lines.len();
        self.lines.retain(|l| l != line);
        self.changed |= self.lines.len() != before;
    }

    pub(crate) fn save(&mut self) -> io::Result<()> {
        if self.changed {
            fs::create_dir_all(self.path.parent().expect("exclude file has a parent"))?;
            fs::write(&self.path, self.lines.join("\n") + "\n")?;
            self.changed = false;
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::repo::tests::run as cmd;

    /// A conventions repository with two layers, usable as clone URL.
    pub(crate) fn remote(dir: &Path) -> PathBuf {
        let remote = dir.join("remote");
        let files = [
            ("general/rules/writing.md", "# Writing\n"),
            (
                "general/rules/python.md",
                "---\npaths:\n  - \"**/*.py\"\n---\n# Python\n",
            ),
            ("general/skills/extend/SKILL.md", "---\nname: extend\n---\n"),
            ("team/rules/team.md", "# Team\n"),
        ];
        for (name, content) in files {
            let path = remote.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
        cmd(&remote, "git", &["init", "-q", "-b", "main"]);
        cmd(&remote, "git", &["add", "-A"]);
        cmd(&remote, "git", &["commit", "-q", "-m", "init"]);
        remote
    }

    pub(crate) fn project(dir: &Path) -> PathBuf {
        let project = dir.join("project");
        fs::create_dir(&project).unwrap();
        cmd(&project, "git", &["init", "-q"]);
        project
    }

    fn sync(project: &Path, remote: &Path, layers: &[&str], claude: bool) -> String {
        let layers: Vec<String> = layers.iter().map(ToString::to_string).collect();
        run(
            project,
            Origin::Url(remote.to_str().unwrap()),
            &layers,
            claude,
        )
        .unwrap()
    }

    fn excludes(project: &Path) -> Vec<String> {
        let text = fs::read_to_string(project.join(".git/info/exclude")).unwrap();
        text.lines().map(str::to_string).collect()
    }

    #[test]
    fn clones_links_and_lists() {
        let tmp = tempfile::tempdir().unwrap();
        let (remote, project) = (remote(tmp.path()), project(tmp.path()));
        let out = sync(&project, &remote, &["general"], false);

        let source = project.canonicalize().unwrap().join(".conventions");
        assert!(source.join("general/rules/writing.md").is_file());
        let link = |p: &str| fs::read_link(project.join(p)).unwrap();
        assert_eq!(
            link(".claude/rules/conventions-general"),
            source.join("general/rules")
        );
        assert_eq!(
            link(".claude/skills/extend"),
            source.join("general/skills/extend")
        );
        assert_eq!(
            link(".agents/skills/extend"),
            source.join("general/skills/extend")
        );

        assert!(out.contains("- .conventions/general/rules/python.md\n"));
        assert!(out.contains("- .conventions/general/rules/writing.md\n"));
        assert!(out.contains("- .conventions/general/skills/extend/SKILL.md\n"));
    }

    #[test]
    fn excludes_everything_once() {
        let tmp = tempfile::tempdir().unwrap();
        let (remote, project) = (remote(tmp.path()), project(tmp.path()));
        sync(&project, &remote, &["general"], false);
        sync(&project, &remote, &["general"], false);
        let lines = excludes(&project);
        for entry in [
            "/.conventions",
            "/.worktrees/",
            "/.claude/worktrees/",
            "/.scratch/",
            "/.claude/rules/conventions-general",
            "/.claude/skills/extend",
            "/.agents/skills/extend",
        ] {
            assert_eq!(lines.iter().filter(|l| *l == entry).count(), 1, "{entry}");
        }
        let status = cmd(
            &project,
            "git",
            &["status", "--porcelain", "--untracked-files=all"],
        );
        assert_eq!(status, "");
    }

    #[test]
    fn notes_a_gitignore_without_agent_dirs() {
        let tmp = tempfile::tempdir().unwrap();
        let (remote, project) = (remote(tmp.path()), project(tmp.path()));
        fs::write(project.join(".gitignore"), "/.claude/worktrees/\n").unwrap();
        let out = sync(&project, &remote, &["general"], true);
        assert!(
            out.contains(".gitignore lacks `.worktrees/` and `.scratch/`:"),
            "{out}"
        );
        assert!(!out.contains("`.claude/worktrees/`"), "{out}");
        // Still ignored, through the exclude file.
        fs::create_dir_all(project.join(".worktrees/topic")).unwrap();
        fs::write(project.join(".worktrees/topic/file"), "").unwrap();
        fs::create_dir_all(project.join(".scratch")).unwrap();
        fs::write(project.join(".scratch/pr.md"), "").unwrap();
        let status = cmd(&project, "git", &["status", "--porcelain"]);
        assert!(!status.contains(".worktrees"), "{status}");
        assert!(!status.contains(".scratch"), "{status}");

        fs::write(
            project.join(".gitignore"),
            ".worktrees\n**/.claude/worktrees/\n.scratch/\n",
        )
        .unwrap();
        let out = sync(&project, &remote, &["general"], true);
        assert!(!out.contains(".gitignore lacks"), "{out}");
    }

    #[test]
    fn claude_output_is_short_once_links_exist() {
        let tmp = tempfile::tempdir().unwrap();
        let (remote, project) = (remote(tmp.path()), project(tmp.path()));
        assert!(sync(&project, &remote, &["general"], true).contains("## Rules"));
        let out = sync(&project, &remote, &["general"], true);
        assert!(!out.contains("## Rules"));
        assert!(out.contains("layers: general"));
        // Other agents always get the full list.
        assert!(sync(&project, &remote, &["general"], false).contains("## Rules"));
    }

    #[test]
    fn switching_layers_removes_old_links() {
        let tmp = tempfile::tempdir().unwrap();
        let (remote, project) = (remote(tmp.path()), project(tmp.path()));
        sync(&project, &remote, &["general"], false);
        sync(&project, &remote, &["team"], false);
        assert!(!project.join(".claude/skills/extend").is_symlink());
        assert!(
            !project
                .join(".claude/rules/conventions-general")
                .is_symlink()
        );
        assert!(project.join(".claude/rules/conventions-team").is_symlink());
    }

    #[test]
    fn keeps_project_files() {
        let tmp = tempfile::tempdir().unwrap();
        let (remote, project) = (remote(tmp.path()), project(tmp.path()));
        let own = project.join(".claude/skills/extend");
        fs::create_dir_all(&own).unwrap();
        sync(&project, &remote, &["general"], false);
        assert!(!own.is_symlink());
    }

    #[test]
    fn unknown_layer_is_skipped() {
        let tmp = tempfile::tempdir().unwrap();
        let (remote, project) = (remote(tmp.path()), project(tmp.path()));
        let out = sync(&project, &remote, &["general", "nope"], false);
        assert!(out.contains("Layers: general."));
    }

    #[test]
    fn clone_failure_is_an_error() {
        let tmp = tempfile::tempdir().unwrap();
        let project = project(tmp.path());
        let missing = tmp.path().join("missing");
        let layers = ["general".to_string()];
        assert!(
            run(
                &project,
                Origin::Url(missing.to_str().unwrap()),
                &layers,
                false
            )
            .is_err()
        );
    }

    #[test]
    fn jj_workspaces_share_one_clone() {
        let tmp = tempfile::tempdir().unwrap();
        let remote = remote(tmp.path());
        let main = tmp.path().join("main");
        fs::create_dir(&main).unwrap();
        cmd(&main, "jj", &["git", "init", "--colocate"]);
        cmd(&main, "jj", &["workspace", "add", "../second"]);
        let second = tmp.path().join("second");

        let out = sync(&second, &remote, &["general"], false);
        assert!(out.contains("- .conventions/general/rules/writing.md"));

        let source = main.canonicalize().unwrap().join(".conventions");
        assert!(source.is_dir(), "clone lives in the default workspace");
        assert_eq!(fs::read_link(second.join(".conventions")).unwrap(), source);
        assert_eq!(
            fs::read_link(second.join(".claude/skills/extend")).unwrap(),
            source.join("general/skills/extend")
        );
        // jj ignores everything we created, in both workspaces.
        sync(&main, &remote, &["general"], false);
        for ws in [&main, &second] {
            let status = cmd(ws, "jj", &["status", "--color=never"]);
            assert!(
                status.contains("The working copy has no changes"),
                "{status}"
            );
        }
    }

    /// A monorepo with the conventions in `conventions/` (committed) and a
    /// project in `app/`.
    fn monorepo(dir: &Path) -> PathBuf {
        let mono = dir.join("mono");
        let remote = remote(dir);
        fs::create_dir_all(mono.join("app")).unwrap();
        cmd(&mono, "git", &["init", "-q", "-b", "main"]);
        fs::rename(remote.join(".git"), dir.join("remote.git")).unwrap();
        fs::rename(&remote, mono.join("conventions")).unwrap();
        fs::write(mono.join("app/AGENTS.md"), "# App\n").unwrap();
        cmd(&mono, "git", &["add", "-A"]);
        cmd(&mono, "git", &["commit", "-q", "-m", "init"]);
        mono
    }

    fn sync_local(project: &Path, layers: &[&str]) -> io::Result<String> {
        let layers: Vec<String> = layers.iter().map(ToString::to_string).collect();
        run(
            project,
            Origin::Dirs(&[PathBuf::from("conventions")]),
            &layers,
            false,
        )
    }

    #[test]
    fn local_source_links_into_the_checkout() {
        let tmp = tempfile::tempdir().unwrap();
        let mono = monorepo(tmp.path());
        let app = mono.join("app");
        let out = sync_local(&app, &["general"]).unwrap();

        let source = mono.canonicalize().unwrap().join("conventions");
        let link = |p: &str| fs::read_link(app.join(p)).unwrap();
        assert_eq!(
            link(".claude/rules/conventions-general"),
            source.join("general/rules")
        );
        assert_eq!(
            link(".claude/skills/extend"),
            source.join("general/skills/extend")
        );
        assert_eq!(
            link(".agents/skills/extend"),
            source.join("general/skills/extend")
        );
        assert!(!mono.join(".conventions").exists(), "nothing cloned");
        assert!(!app.join(".conventions").exists());

        assert!(out.contains("Source: `../conventions/`, a directory of this checkout"));
        assert!(
            out.contains("- ../conventions/general/rules/writing.md\n"),
            "{out}"
        );
        assert!(out.contains("- ../conventions/general/skills/extend/SKILL.md\n"));

        let lines = excludes(&mono);
        for entry in [
            "/app/.claude/rules/conventions-general",
            "/app/.claude/skills/extend",
            "/app/.agents/skills/extend",
            "/.worktrees/",
        ] {
            assert!(lines.iter().any(|l| l == entry), "{entry}: {lines:?}");
        }
        assert!(!lines.iter().any(|l| l == "/.conventions"));
        let status = cmd(
            &mono,
            "git",
            &["status", "--porcelain", "--untracked-files=all"],
        );
        assert_eq!(status, "");
    }

    #[test]
    fn layers_come_from_the_first_source_that_has_them() {
        let tmp = tempfile::tempdir().unwrap();
        let mono = monorepo(tmp.path());
        for (name, content) in [
            ("internal/team/rules/own.md", "# Own\n"),
            ("internal/general/rules/shadowed.md", "# Shadowed\n"),
            (
                "internal/inside/skills/deploy/SKILL.md",
                "---\nname: deploy\n---\n",
            ),
        ] {
            let path = mono.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
        let app = mono.join("app");
        let layers: Vec<String> = ["general", "inside", "team"]
            .iter()
            .map(ToString::to_string)
            .collect();
        let out = run(
            &app,
            Origin::Dirs(&[PathBuf::from("conventions"), PathBuf::from("internal")]),
            &layers,
            false,
        )
        .unwrap();

        let root = mono.canonicalize().unwrap();
        let link = |p: &str| fs::read_link(app.join(p)).unwrap();
        assert_eq!(
            link(".claude/rules/conventions-general"),
            root.join("conventions/general/rules")
        );
        assert_eq!(
            link(".claude/rules/conventions-team"),
            root.join("conventions/team/rules")
        );
        assert_eq!(
            link(".claude/skills/deploy"),
            root.join("internal/inside/skills/deploy")
        );
        assert!(
            out.contains("Source: `../conventions/`, `../internal/`, directories of this checkout"),
            "{out}"
        );
        assert!(
            out.contains("- ../internal/inside/skills/deploy/SKILL.md\n"),
            "{out}"
        );
        assert!(!out.contains("shadowed"), "{out}");

        // Dropping a source removes its links and their excludes.
        sync_local(&app, &["general"]).unwrap();
        assert!(!app.join(".claude/skills/deploy").exists());
        assert!(
            !excludes(&mono)
                .iter()
                .any(|l| l == "/app/.claude/skills/deploy")
        );

        // A link of the project's own is kept, also at a path the tool used.
        let own = tmp.path().join("own-skill");
        fs::create_dir(&own).unwrap();
        symlink(&own, app.join(".claude/skills/deploy")).unwrap();
        let mut ex = Excludes::load(mono.join(".git/info/exclude")).unwrap();
        ex.add("/app/.claude/skills/deploy");
        ex.save().unwrap();
        sync_local(&app, &["general"]).unwrap();
        assert_eq!(
            fs::read_link(app.join(".claude/skills/deploy")).unwrap(),
            own
        );
    }

    #[test]
    fn local_source_at_the_root() {
        let tmp = tempfile::tempdir().unwrap();
        let mono = monorepo(tmp.path());
        let out = sync_local(&mono, &["general", "team"]).unwrap();
        assert!(out.contains("- conventions/team/rules/team.md\n"), "{out}");
        assert!(
            excludes(&mono)
                .iter()
                .any(|l| l == "/.claude/rules/conventions-team")
        );
    }

    #[test]
    fn local_source_of_a_worktree_is_its_own_copy() {
        let tmp = tempfile::tempdir().unwrap();
        let mono = monorepo(tmp.path());
        cmd(&mono, "git", &["worktree", "add", "-q", "../wt"]);
        let wt = tmp.path().join("wt");
        sync_local(&wt.join("app"), &["general"]).unwrap();
        assert_eq!(
            fs::read_link(wt.join("app/.claude/rules/conventions-general")).unwrap(),
            wt.canonicalize().unwrap().join("conventions/general/rules")
        );
        assert!(!wt.join(".conventions").exists());
        // The exclude file is the shared one.
        assert!(
            excludes(&mono)
                .iter()
                .any(|l| l == "/app/.claude/rules/conventions-general")
        );
        let status = cmd(
            &wt,
            "git",
            &["status", "--porcelain", "--untracked-files=all"],
        );
        assert_eq!(status, "");
    }

    #[test]
    fn local_source_replaces_links_into_the_clone() {
        let tmp = tempfile::tempdir().unwrap();
        let mono = monorepo(tmp.path());
        let app = mono.join("app");
        let remote = tmp.path().join("remote.git");
        sync(&app, &remote, &["general"], false);
        let clone = mono.canonicalize().unwrap().join(".conventions");
        assert!(
            fs::read_link(app.join(".claude/skills/extend"))
                .unwrap()
                .starts_with(&clone)
        );
        sync_local(&app, &["general"]).unwrap();
        let source = mono.canonicalize().unwrap().join("conventions");
        assert_eq!(
            fs::read_link(app.join(".claude/skills/extend")).unwrap(),
            source.join("general/skills/extend")
        );
    }

    #[test]
    fn local_source_must_be_a_directory_of_the_workspace() {
        let tmp = tempfile::tempdir().unwrap();
        let mono = monorepo(tmp.path());
        let layers = ["general".to_string()];
        for dir in ["missing", "../mono/conventions", "/abs", ""] {
            let result = run(&mono, Origin::Dirs(&[PathBuf::from(dir)]), &layers, false);
            assert!(result.is_err(), "{dir}");
        }
    }
}
