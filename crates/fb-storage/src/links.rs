use std::collections::{HashMap, HashSet};

use crate::work::{Line, LineKind};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LinkError {
    #[error("line links to an unknown line: {0}")]
    Unknown(String),
    #[error("line links to itself: {0}")]
    Itself(String),
    #[error("line links twice: {0}")]
    Twice(String),
    #[error("a router leads by its routes: {0}")]
    Router(String),
    #[error("links make a cycle: {0}")]
    Cycle(String),
}

pub fn check_links(lines: &[Line]) -> Result<(), LinkError> {
    let known: HashSet<&str> = lines.iter().map(|l| l.automation_id.as_str()).collect();
    for line in lines {
        let id = line.automation_id.as_str();
        if let Some(target) = line.next.iter().find(|t| !known.contains(t.as_str())) {
            return Err(LinkError::Unknown(target.clone()));
        }
        if line.next.iter().any(|t| t == id) {
            return Err(LinkError::Itself(id.to_owned()));
        }
        let mut seen = HashSet::new();
        if let Some(target) = line.next.iter().find(|t| !seen.insert(t.as_str())) {
            return Err(LinkError::Twice(target.clone()));
        }
        if line.kind == LineKind::Router && !line.next.is_empty() {
            return Err(LinkError::Router(id.to_owned()));
        }
    }
    acyclic(lines)
}

#[must_use]
pub fn chain_order<'a>(lines: &'a [Line], origin: &str) -> Vec<&'a str> {
    let mut reached: HashSet<&str> = HashSet::new();
    let mut open = vec![origin];
    while let Some(id) = open.pop() {
        if let Some(line) = lines.iter().find(|l| l.automation_id == id)
            && reached.insert(line.automation_id.as_str())
        {
            open.extend(line.next.iter().map(String::as_str));
        }
    }
    let mut order: Vec<&str> = Vec::new();
    while let Some(free) = lines.iter().find(|line| {
        let id = line.automation_id.as_str();
        reached.contains(id)
            && !order.contains(&id)
            && leading_to(lines, id).all(|before| {
                !reached.contains(before.automation_id.as_str())
                    || order.contains(&before.automation_id.as_str())
            })
    }) {
        order.push(&free.automation_id);
    }
    order
}

pub fn leading_to<'a>(lines: &'a [Line], id: &'a str) -> impl Iterator<Item = &'a Line> {
    lines
        .iter()
        .filter(move |line| line.next.iter().any(|next| next == id))
}

#[must_use]
pub fn follows<'a>(lines: &'a [Line], origin: &str, ran: &str) -> Option<&'a str> {
    let order = chain_order(lines, origin);
    let next = order.get(order.iter().position(|id| *id == ran)? + 1)?;
    lines
        .iter()
        .find(|line| line.automation_id == *next && line.runs())
        .map(|line| line.automation_id.as_str())
}

fn acyclic(lines: &[Line]) -> Result<(), LinkError> {
    let next: HashMap<&str, Vec<&str>> = lines
        .iter()
        .map(|l| {
            (
                l.automation_id.as_str(),
                l.next.iter().map(String::as_str).collect(),
            )
        })
        .collect();
    let mut done: HashSet<&str> = HashSet::new();
    for line in lines {
        let mut path: Vec<&str> = Vec::new();
        if let Some(back) = visit(line.automation_id.as_str(), &next, &mut done, &mut path) {
            return Err(LinkError::Cycle(back.to_owned()));
        }
    }
    Ok(())
}

fn visit<'a>(
    id: &'a str,
    next: &HashMap<&'a str, Vec<&'a str>>,
    done: &mut HashSet<&'a str>,
    path: &mut Vec<&'a str>,
) -> Option<&'a str> {
    if done.contains(id) {
        return None;
    }
    if path.contains(&id) {
        return Some(id);
    }
    path.push(id);
    for target in next.get(id).into_iter().flatten() {
        if let Some(back) = visit(target, next, done, path) {
            return Some(back);
        }
    }
    path.pop();
    done.insert(id);
    None
}

#[cfg(test)]
mod follows_tests {
    use rstest::rstest;

    use super::*;
    use crate::work::Harness;

    fn claude(id: &str, next: &[&str]) -> Line {
        Line {
            kind: LineKind::Agent,
            harness: Some(Harness::ClaudeCode),
            next: next.iter().map(|n| (*n).to_owned()).collect(),
            ..Line::workflow(id, id)
        }
    }

    #[rstest]
    #[case::the_first_branch_of_a_fork("code", Some("test"))]
    #[case::the_other_branch("test", Some("doc"))]
    #[case::a_next_line_that_cannot_run("doc", None)]
    #[case::an_unknown_line("ghost", None)]
    fn the_line_that_follows(#[case] ran: &str, #[case] next: Option<&str>) {
        let lines = vec![
            claude("code", &["test", "doc"]),
            claude("test", &[]),
            claude("doc", &["ship"]),
            Line::workflow("ship", "ship"),
        ];

        assert_eq!(follows(&lines, "code", ran), next);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::router::Router;
    use rstest::rstest;

    fn line(id: &str, next: &[&str]) -> Line {
        Line {
            next: next.iter().map(|n| (*n).to_owned()).collect(),
            ..Line::workflow(id, id)
        }
    }

    fn router(id: &str, next: &[&str]) -> Line {
        let mut line = line(id, next);
        line.kind = LineKind::Router;
        line.router = Some(Router::new("json", Vec::new(), vec!["a".to_owned()]).unwrap());
        line
    }

    #[rstest]
    #[case::none(vec![line("a", &[]), line("b", &[])], Ok(()))]
    #[case::chain(vec![line("a", &["b"]), line("b", &["c"]), line("c", &[])], Ok(()))]
    #[case::fan_out(vec![line("a", &["b", "c"]), line("b", &[]), line("c", &[])], Ok(()))]
    #[case::join(vec![line("a", &["c"]), line("b", &["c"]), line("c", &[])], Ok(()))]
    #[case::diamond(
        vec![line("a", &["b", "c"]), line("b", &["d"]), line("c", &["d"]), line("d", &[])],
        Ok(())
    )]
    #[case::unknown(vec![line("a", &["ghost"])], Err(LinkError::Unknown("ghost".into())))]
    #[case::itself(vec![line("a", &["a"])], Err(LinkError::Itself("a".into())))]
    #[case::twice(
        vec![line("a", &["b", "b"]), line("b", &[])],
        Err(LinkError::Twice("b".into()))
    )]
    #[case::router(
        vec![router("r", &["a"]), line("a", &[])],
        Err(LinkError::Router("r".into()))
    )]
    #[case::router_without_links(vec![router("r", &[]), line("a", &[])], Ok(()))]
    #[case::cycle_two(
        vec![line("a", &["b"]), line("b", &["a"])],
        Err(LinkError::Cycle("a".into()))
    )]
    #[case::cycle_three(
        vec![line("a", &["b"]), line("b", &["c"]), line("c", &["a"])],
        Err(LinkError::Cycle("a".into()))
    )]
    #[case::unknown_before_itself(
        vec![line("a", &["a", "ghost"])],
        Err(LinkError::Unknown("ghost".into()))
    )]
    #[case::itself_before_twice(
        vec![line("a", &["b", "b", "a"]), line("b", &[])],
        Err(LinkError::Itself("a".into()))
    )]
    fn checks_the_links(#[case] lines: Vec<Line>, #[case] expected: Result<(), LinkError>) {
        assert_eq!(check_links(&lines), expected);
    }

    fn graph(links: &[(&str, &[&str])]) -> Vec<Line> {
        links
            .iter()
            .map(|(id, next)| Line {
                next: next.iter().map(|n| (*n).to_owned()).collect(),
                ..Line::workflow(id, id)
            })
            .collect()
    }

    #[rstest::rstest]
    #[case::from_the_start("code", &["code", "review", "security", "qa"])]
    #[case::from_a_branch("security", &["security", "qa"])]
    #[case::from_the_end("qa", &["qa"])]
    #[case::from_nowhere("gone", &[])]
    fn a_chain_runs_each_line_after_those_that_lead_to_it(
        #[case] origin: &str,
        #[case] expected: &[&str],
    ) {
        let lines = graph(&[
            ("qa", &[]),
            ("code", &["security", "review"]),
            ("review", &["qa"]),
            ("security", &["qa"]),
        ]);
        assert_eq!(chain_order(&lines, origin), expected);
    }
}
