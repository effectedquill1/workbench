//! Obsidian Markdown for the Redmine sync: one generated index and one summary per issue.
//!
//! Pure and deterministic: the same projects and issues, in any order, give the same files.
//! Text from Redmine is escaped so it renders literally, never as links, embeds, tags, HTML
//! or math, and YAML properties are double-quoted. Personal notes are linked, never written.

use serde_json::Value;
use std::collections::BTreeMap;

const ROOT: &str = "Generated/Redmine";

struct Issue<'a> {
    id: u64,
    project: u64,
    subject: &'a str,
    status: &'a str,
    assignee: Option<&'a str>,
    due: Option<&'a str>,
    updated: &'a str,
}

pub fn render(
    projects: &[Value],
    issues: &[Value],
) -> Result<BTreeMap<String, String>, &'static str> {
    let mut names = BTreeMap::new();
    for project in projects {
        let id = id(&project["id"]).ok_or("project id must be a positive integer")?;
        let name = text(&project["name"]).ok_or("project name is required")?;
        if names.insert(id, name).is_some() {
            return Err("duplicate project id");
        }
    }
    let mut parsed = BTreeMap::new();
    for value in issues {
        let issue = parse(value)?;
        if !names.contains_key(&issue.project) {
            return Err("issue belongs to a project that was not selected");
        }
        if parsed.insert(issue.id, issue).is_some() {
            return Err("duplicate issue id");
        }
    }
    let mut files = BTreeMap::new();
    for issue in parsed.values() {
        let path = format!("{ROOT}/{}/{}.md", issue.project, issue.id);
        files.insert(path, page(issue, names[&issue.project]));
    }
    files.insert(format!("{ROOT}/Index.md"), index(&names, &parsed));
    Ok(files)
}

fn parse(v: &Value) -> Result<Issue<'_>, &'static str> {
    let assignee = match &v["assigned_to"] {
        Value::Null => None,
        a => Some(text(&a["name"]).ok_or("issue assignee needs a name")?),
    };
    let due = match &v["due_date"] {
        Value::Null => None,
        d => Some(
            d.as_str()
                .filter(|d| is_date(d))
                .ok_or("issue due_date must be YYYY-MM-DD")?,
        ),
    };
    text(&v["project"]["name"]).ok_or("issue project name is required")?;
    Ok(Issue {
        id: id(&v["id"]).ok_or("issue id must be a positive integer")?,
        project: id(&v["project"]["id"]).ok_or("issue project id must be a positive integer")?,
        subject: text(&v["subject"]).ok_or("issue subject is required")?,
        status: text(&v["status"]["name"]).ok_or("issue status name is required")?,
        assignee,
        due,
        updated: (v["updated_on"].as_str())
            .filter(|u| is_time(u))
            .ok_or("issue updated_on must be an ISO 8601 time")?,
    })
}

fn id(v: &Value) -> Option<u64> {
    v.as_u64().filter(|&n| n > 0)
}

fn text(v: &Value) -> Option<&str> {
    v.as_str().filter(|s| !clean(s).is_empty())
}

/// Every digit becomes `0`, so a date or time can be checked against a fixed shape.
fn shape(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_ascii_digit() { '0' } else { c })
        .collect()
}

fn is_date(s: &str) -> bool {
    shape(s) == "0000-00-00"
}

fn is_time(s: &str) -> bool {
    let shape = shape(s);
    let Some(rest) = shape.strip_prefix("0000-00-00T00:00:00") else {
        return false;
    };
    let rest = rest
        .strip_prefix('.')
        .map_or(rest, |f| f.trim_start_matches('0'));
    matches!(rest, "Z" | "+00:00" | "-00:00")
}

/// Line breaks, other control characters, invisible direction or width marks, and the
/// noncharacters YAML refuses.
fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}')
        || matches!(
            c,
            '\u{2060}'..='\u{2069}' | '\u{feff}' | '\u{fffe}' | '\u{ffff}'
        )
}

/// One line of visible text: hidden characters become spaces and runs of space collapse.
fn clean(s: &str) -> String {
    let spaced: String = s.chars().map(|c| if hidden(c) { ' ' } else { c }).collect();
    spaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Markdown that Obsidian shows literally: every active character is backslash-escaped.
fn md(s: &str) -> String {
    let mut out = String::new();
    for c in clean(s).chars() {
        if "\\`*_[]()<>#!|~=$%^&:{}".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// A double-quoted YAML scalar on one line.
fn yaml(s: &str) -> String {
    format!(
        "\"{}\"",
        clean(s).replace('\\', "\\\\").replace('"', "\\\"")
    )
}

fn page(i: &Issue, project: &str) -> String {
    let property = |v: Option<&str>| v.map_or("null".to_string(), yaml);
    let notes = format!("[[Notes/Redmine/{}|My notes]]", i.id);
    format!(
        "---\ntitle: {title}\nid: {id}\nproject_id: {pid}\nproject: {project_q}\n\
         status: {status_q}\nassignee: {assignee_q}\ndue: {due_q}\nupdated: {updated_q}\n\
         tags:\n  - redmine\n---\n# {subject}\n\n\
         Redmine issue #{id} in {project_md}. Workbench rewrites this page on every sync, \
         so keep your own notes in {notes}.\n\n\
         - **Status:** {status}\n- **Assignee:** {assignee}\n- **Due:** {due}\n\
         - **Updated:** {updated}\n\n[[{ROOT}/Index|Redmine index]] · {notes}\n",
        title = yaml(i.subject),
        id = i.id,
        pid = i.project,
        project_q = yaml(project),
        status_q = yaml(i.status),
        assignee_q = property(i.assignee),
        due_q = property(i.due),
        updated_q = yaml(i.updated),
        subject = md(i.subject),
        project_md = md(project),
        status = md(i.status),
        assignee = i.assignee.map_or("Unassigned".to_string(), md),
        due = i.due.unwrap_or("No due date"),
        updated = i.updated,
    )
}

fn index(names: &BTreeMap<u64, &str>, issues: &BTreeMap<u64, Issue>) -> String {
    let mut order: Vec<_> = names.iter().collect();
    order.sort_by_key(|(id, name)| (name.to_lowercase(), **name, **id));
    let mut out = String::from(
        "# Redmine issues\n\nGenerated by Workbench from the selected Redmine projects \
         and rewritten on every sync.\n",
    );
    for (pid, name) in order {
        let listed: Vec<_> = issues.values().filter(|i| i.project == *pid).collect();
        let count = match listed.len() {
            0 => "No issues".to_string(),
            1 => "1 issue".to_string(),
            n => format!("{n} issues"),
        };
        out += &format!("\n## {}\n\nProject {pid} · {count}\n", md(name));
        if !listed.is_empty() {
            out.push('\n');
        }
        for i in listed {
            let link = format!("[[{ROOT}/{pid}/{0}|#{0}]]", i.id);
            out += &format!("- {link} {} · {}\n", md(i.subject), md(i.status));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn issue(id: u64, project: u64, subject: &str) -> Value {
        json!({"id": id, "project": {"id": project, "name": "Lighthouse"}, "subject": subject,
            "status": {"name": "New"}, "updated_on": "2031-04-02T08:15:00Z"})
    }

    fn projects() -> Vec<Value> {
        vec![
            json!({"id": 7, "name": "Orchard"}),
            json!({"id": 3, "name": "Lighthouse"}),
        ]
    }

    #[test]
    fn renders_an_index_and_one_page_per_issue_in_any_order() {
        let mut issues = vec![issue(12, 3, "Paint the rail"), issue(5, 3, "Fix the lamp")];
        issues[0]["assigned_to"] = json!({"name": "Ada Keeper"});
        issues[0]["due_date"] = json!("2031-05-01");
        let files = render(&projects(), &issues).unwrap();
        let keys: Vec<_> = files.keys().map(String::as_str).collect();
        let pages = ["Generated/Redmine/3/12.md", "Generated/Redmine/3/5.md"];
        assert_eq!(keys, [pages[0], pages[1], "Generated/Redmine/Index.md"]);
        let mut reordered = issues.clone();
        reordered.reverse();
        let projects: Vec<_> = projects().into_iter().rev().collect();
        assert_eq!(render(&projects, &reordered).unwrap(), files);

        let index = &files["Generated/Redmine/Index.md"];
        let lighthouse = index.find("## Lighthouse").unwrap();
        assert!(lighthouse < index.find("## Orchard").unwrap());
        assert!(index.contains("- [[Generated/Redmine/3/5|#5]] Fix the lamp · New\n"));
        assert!(index.find("|#5]]").unwrap() < index.find("|#12]]").unwrap());
        assert!(index.contains("Project 3 · 2 issues") && index.contains("Project 7 · No issues"));

        let page = &files[pages[0]];
        let front = "---\ntitle: \"Paint the rail\"\nid: 12\nproject_id: 3\nproject: \"Lighthouse\"\n\
            status: \"New\"\nassignee: \"Ada Keeper\"\ndue: \"2031-05-01\"\n\
            updated: \"2031-04-02T08:15:00Z\"\ntags:\n  - redmine\n---\n# Paint the rail\n";
        assert!(page.starts_with(front), "{page}");
        assert!(page.contains("[[Notes/Redmine/12|My notes]]"));
        assert!(page.contains("[[Generated/Redmine/Index|Redmine index]]"));
        let plain = &files[pages[1]];
        assert!(plain.contains("assignee: null\ndue: null\n") && plain.contains("Unassigned"));
    }

    #[test]
    fn hostile_text_stays_literal_in_the_body_and_quoted_in_properties() {
        let subject = "![x](https://img.test/a.png) [[Secret]] #tag <img src=x> $x$ %%c%%\n\
            ---\nkey: \"v\" \\ \u{202e}end";
        let files = render(&projects(), &[issue(9, 7, subject)]).unwrap();
        let page = &files["Generated/Redmine/7/9.md"];
        let title = page.lines().nth(1).unwrap();
        assert_eq!(
            title,
            r#"title: "![x](https://img.test/a.png) [[Secret]] #tag <img src=x> $x$ %%c%% --- key: \"v\" \\ end""#
        );
        assert_eq!(page.matches("\n---\n").count(), 1);
        let body = page.split_once("\n---\n").unwrap().1;
        for text in [body, &files["Generated/Redmine/Index.md"]] {
            for active in [
                "![", "[[Secret", " #tag", " <img", "$x$", "%%c", "---\nkey", "\u{202e}",
            ] {
                assert!(!text.contains(active), "{active} in {text}");
            }
        }
        assert!(page.contains(r"\!\[x\]\(https\://img.test/a.png\) \[\[Secret\]\] \#tag"));
    }

    #[test]
    fn rejects_invalid_duplicate_and_unselected_input() {
        let ok = issue(1, 3, "Ok");
        let with = |field: &str, value: Value| {
            let mut bad = ok.clone();
            bad[field] = value;
            vec![bad]
        };
        for (issues, error) in [
            (vec![ok.clone(), ok.clone()], "duplicate issue id"),
            (
                vec![issue(2, 99, "Far")],
                "issue belongs to a project that was not selected",
            ),
            (
                with("id", json!("1")),
                "issue id must be a positive integer",
            ),
            (
                with("subject", json!(" \u{200b}\u{202e}\n")),
                "issue subject is required",
            ),
            (
                with("due_date", json!("dddd-dd-dd")),
                "issue due_date must be YYYY-MM-DD",
            ),
            (
                with("updated_on", json!("dddd-dd-ddTdd:dd:ddZ")),
                "issue updated_on must be an ISO 8601 time",
            ),
            (
                with("due_date", json!("01/05/2031")),
                "issue due_date must be YYYY-MM-DD",
            ),
            (
                with("updated_on", json!("09:30")),
                "issue updated_on must be an ISO 8601 time",
            ),
            (
                with("assigned_to", json!({"id": 4})),
                "issue assignee needs a name",
            ),
            (with("status", json!({})), "issue status name is required"),
        ] {
            assert_eq!(render(&projects(), &issues), Err(error));
        }
        let twice = [projects(), projects()].concat();
        assert_eq!(render(&twice, &[]), Err("duplicate project id"));
        let unnamed = [json!({"id": 1})];
        assert_eq!(render(&unnamed, &[]), Err("project name is required"));
    }
}
