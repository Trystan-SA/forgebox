use std::fs;
use std::io;
use std::path::Path;

use fb_storage::{Name, Skill, Skipped};

pub const FOLDER: &str = ".claude/skills";

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Installed {
    pub written: Vec<String>,
    pub skipped: Vec<Skipped>,
}

pub fn install(dir: &Path, skills: &[Skill]) -> io::Result<Installed> {
    let mut done = Installed::default();
    for skill in skills {
        if Name::parse(&skill.name).is_err() {
            done.skipped.push(Skipped {
                name: skill.name.clone(),
                reason: "the name is not a valid skill name".into(),
            });
            continue;
        }
        let folder = dir.join(FOLDER).join(&skill.name);
        if folder.exists() {
            done.skipped.push(Skipped {
                name: skill.name.clone(),
                reason: format!("the repository already has {FOLDER}/{}", skill.name),
            });
            continue;
        }
        fs::create_dir_all(&folder)?;
        fs::write(folder.join("SKILL.md"), skill.markdown())?;
        done.written.push(skill.name.clone());
    }
    if !done.written.is_empty() {
        exclude(dir)?;
    }
    Ok(done)
}

fn exclude(dir: &Path) -> io::Result<()> {
    let git = dir.join(".git");
    if !git.is_dir() {
        return Ok(());
    }
    let info = git.join("info");
    fs::create_dir_all(&info)?;
    let file = info.join("exclude");
    let current = match fs::read_to_string(&file) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::NotFound => String::new(),
        Err(err) => return Err(err),
    };
    let line = format!("{FOLDER}/");
    if current.lines().any(|existing| existing == line) {
        return Ok(());
    }
    let separator = if current.is_empty() || current.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    fs::write(&file, format!("{current}{separator}{line}\n"))
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, Utc};
    use fb_storage::Scope;
    use tempfile::tempdir;

    use super::*;

    fn skill(name: &str, description: &str) -> Skill {
        let at = DateTime::<Utc>::from_timestamp(1_700_000_000, 0).unwrap();
        Skill {
            id: format!("id-{name}"),
            project_id: "p1".into(),
            name: name.into(),
            description: description.into(),
            instructions: format!("how to {name}"),
            scope: Scope::Project,
            owner: String::new(),
            created_by: "ana".into(),
            created_at: at,
            updated_at: at,
        }
    }

    #[test]
    fn a_skill_is_a_skill_file_in_the_claude_folder() {
        let dir = tempdir().unwrap();
        let done = install(dir.path(), &[skill("review", "Review a change")]).unwrap();
        assert_eq!(done.written, ["review"]);
        assert!(done.skipped.is_empty());
        let text = fs::read_to_string(dir.path().join(".claude/skills/review/SKILL.md")).unwrap();
        assert_eq!(
            text,
            "---\nname: review\ndescription: \"Review a change\"\n---\n\nhow to review\n"
        );
    }

    #[test]
    fn several_skills_are_written_side_by_side() {
        let dir = tempdir().unwrap();
        let done = install(dir.path(), &[skill("a", "d"), skill("b", "d")]).unwrap();
        assert_eq!(done.written, ["a", "b"]);
        assert!(dir.path().join(".claude/skills/a/SKILL.md").is_file());
        assert!(dir.path().join(".claude/skills/b/SKILL.md").is_file());
    }

    #[test]
    fn a_folder_the_repository_already_has_is_kept() {
        let dir = tempdir().unwrap();
        let own = dir.path().join(".claude/skills/review");
        fs::create_dir_all(&own).unwrap();
        fs::write(own.join("SKILL.md"), "the repository's own").unwrap();
        let done = install(dir.path(), &[skill("review", "d"), skill("other", "d")]).unwrap();
        assert_eq!(done.written, ["other"]);
        assert_eq!(
            done.skipped,
            [Skipped {
                name: "review".into(),
                reason: "the repository already has .claude/skills/review".into()
            }]
        );
        assert_eq!(
            fs::read_to_string(own.join("SKILL.md")).unwrap(),
            "the repository's own"
        );
    }

    #[test]
    fn a_name_that_could_leave_the_folder_is_never_written() {
        let dir = tempdir().unwrap();
        let done = install(
            dir.path(),
            &[skill("../escape", "d"), skill("a/b", "d"), skill("", "d")],
        )
        .unwrap();
        assert!(done.written.is_empty());
        assert_eq!(done.skipped.len(), 3);
        assert!(!dir.path().join(".claude").exists());
        assert!(!dir.path().join("escape").exists());
    }

    #[test]
    fn nothing_to_install_writes_nothing() {
        let dir = tempdir().unwrap();
        fs::create_dir(dir.path().join(".git")).unwrap();
        assert_eq!(install(dir.path(), &[]).unwrap(), Installed::default());
        assert!(!dir.path().join(".claude").exists());
        assert!(!dir.path().join(".git/info").exists());
    }

    #[test]
    fn the_folder_is_excluded_from_git_once() {
        let dir = tempdir().unwrap();
        fs::create_dir_all(dir.path().join(".git/info")).unwrap();
        fs::write(dir.path().join(".git/info/exclude"), "*.log").unwrap();
        install(dir.path(), &[skill("a", "d")]).unwrap();
        install(dir.path(), &[skill("b", "d")]).unwrap();
        let text = fs::read_to_string(dir.path().join(".git/info/exclude")).unwrap();
        assert_eq!(text, "*.log\n.claude/skills/\n");
    }

    #[test]
    fn the_exclude_file_is_created_when_the_repository_has_none() {
        let dir = tempdir().unwrap();
        fs::create_dir(dir.path().join(".git")).unwrap();
        install(dir.path(), &[skill("a", "d")]).unwrap();
        let text = fs::read_to_string(dir.path().join(".git/info/exclude")).unwrap();
        assert_eq!(text, ".claude/skills/\n");
    }

    #[test]
    fn a_working_copy_without_git_gets_no_exclude() {
        let dir = tempdir().unwrap();
        install(dir.path(), &[skill("a", "d")]).unwrap();
        assert!(!dir.path().join(".git").exists());
    }

    #[test]
    fn a_folder_that_cannot_be_written_is_an_error() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join(".claude"), "a file, not a folder").unwrap();
        assert!(install(dir.path(), &[skill("a", "d")]).is_err());
    }
}
