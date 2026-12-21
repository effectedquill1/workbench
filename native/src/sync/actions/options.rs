//! Choices for manual Redmine actions, read from responses the caller has already
//! fetched. Pure parsing with no network: every choice is a positive id and a visible
//! name, kept in the order Redmine sent them.
use serde_json::Value;
use std::collections::HashSet;

pub type Choices = Result<Vec<(u64, String)>, &'static str>;

const MEMBER_CAP: usize = 5000;
const NAME_CHARS: usize = 255;
const INVALID: &str = "Redmine sent choices Workbench cannot read.";
const DUPLICATE: &str = "Redmine listed the same choice twice.";
const CHANGED: &str = "The member list changed while loading. Try again.";
const TOO_MANY: &str = "The project has more than 5000 members.";
const OTHER_PROJECT: &str = "Redmine listed a member of another project.";

/// Statuses the issue may move to, without the one it has. Empty when Redmine did not
/// list them (it needs `include=allowed_statuses`).
pub fn statuses(issue: &Value) -> Choices {
    let Some(list) = present(issue, "allowed_statuses")? else {
        return Ok(Vec::new());
    };
    let current = issue["status"]
        .get("id")
        .and_then(positive)
        .ok_or(INVALID)?;
    let mut out = choices(list, |_| Ok(true))?;
    out.retain(|(id, _)| *id != current);
    Ok(out)
}

/// Active time entry activities. An entry without `active` counts as active.
pub fn activities(response: &Value) -> Choices {
    let Some(list) = present(response, "time_entry_activities")? else {
        return Ok(Vec::new());
    };
    choices(list, |item| match item.get("active") {
        None => Ok(true),
        Some(Value::Bool(active)) => Ok(*active),
        Some(_) => Err(INVALID),
    })
}

/// Users and groups of one project, read page by page from `get(offset)`. Groups end
/// in " (group)". Any page that does not add up refuses the whole list.
pub fn members(project: u64, mut get: impl FnMut(usize) -> Result<Value, &'static str>) -> Choices {
    if project == 0 {
        return Err(INVALID);
    }
    let (mut out, mut seen, mut total, mut offset) = (Vec::new(), HashSet::new(), None, 0);
    loop {
        let page = get(offset)?;
        let count = |key| {
            let n = page.get(key).and_then(Value::as_u64).ok_or(INVALID)?;
            usize::try_from(n).map_err(|_| INVALID)
        };
        let (all, at, limit) = (count("total_count")?, count("offset")?, count("limit")?);
        let items = page["memberships"].as_array().ok_or(INVALID)?;
        if all > MEMBER_CAP {
            return Err(TOO_MANY);
        }
        if at != offset || limit == 0 || items.len() > limit {
            return Err(INVALID);
        }
        let short = items.is_empty() && offset < all;
        if *total.get_or_insert(all) != all || offset + items.len() > all || short {
            return Err(CHANGED);
        }
        for item in items {
            match item["project"].get("id").and_then(positive) {
                Some(id) if id == project => {}
                Some(_) => return Err(OTHER_PROJECT),
                None => return Err(INVALID),
            }
            let choice = match (item.get("user"), item.get("group")) {
                (Some(user), None) => named(user)?,
                (None, Some(group)) => named(group).map(|(id, n)| (id, format!("{n} (group)")))?,
                _ => return Err(INVALID),
            };
            if !seen.insert(choice.0) {
                return Err(DUPLICATE);
            }
            out.push(choice);
        }
        offset += items.len();
        if offset >= all {
            return Ok(out);
        }
    }
}

/// The array under `key`; `None` when Redmine left it out.
fn present<'a>(response: &'a Value, key: &str) -> Result<Option<&'a Vec<Value>>, &'static str> {
    match response.as_object().ok_or(INVALID)?.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(list)) => Ok(Some(list)),
        Some(_) => Err(INVALID),
    }
}

fn choices(list: &[Value], mut keep: impl FnMut(&Value) -> Result<bool, &'static str>) -> Choices {
    let (mut out, mut seen) = (Vec::new(), HashSet::new());
    for item in list {
        let (id, name) = named(item)?;
        if !seen.insert(id) {
            return Err(DUPLICATE);
        }
        if keep(item)? {
            out.push((id, name));
        }
    }
    Ok(out)
}

fn named(item: &Value) -> Result<(u64, String), &'static str> {
    let id = item.get("id").and_then(positive).ok_or(INVALID)?;
    let name = item
        .get("name")
        .and_then(Value::as_str)
        .filter(|s| visible(s));
    Ok((id, name.ok_or(INVALID)?.to_owned()))
}

fn positive(v: &Value) -> Option<u64> {
    v.as_u64().filter(|&n| n > 0)
}

/// Not blank, not too long, and free of control, invisible and direction characters.
pub(super) fn visible(s: &str) -> bool {
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}')
            || matches!(
                c,
                '\u{2060}'..='\u{2069}' | '\u{feff}' | '\u{fffe}' | '\u{ffff}'
            )
    };
    !s.trim().is_empty() && s.chars().count() <= NAME_CHARS && !s.chars().any(hidden)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::VecDeque;

    fn page(total: usize, offset: usize, limit: usize, items: Vec<Value>) -> Value {
        json!({ "memberships": items, "total_count": total, "offset": offset, "limit": limit })
    }

    fn member(kind: &str, id: u64, name: &str) -> Value {
        json!({ "id": id * 10, "project": { "id": 7, "name": "Demo" },
                kind: { "id": id, "name": name }, "roles": [{ "id": 3, "name": "Developer" }] })
    }

    fn run(project: u64, pages: Vec<Value>) -> (Choices, Vec<usize>) {
        let (mut pages, mut asked) = (VecDeque::from(pages), Vec::new());
        let got = members(project, |offset| {
            asked.push(offset);
            pages.pop_front().ok_or("no more pages")
        });
        (got, asked)
    }

    fn own(list: &[(u64, &str)]) -> Choices {
        Ok(list.iter().map(|&(id, n)| (id, n.to_owned())).collect())
    }

    #[test]
    fn statuses_keep_server_order_without_the_current_one() {
        let issue = json!({ "status": { "id": 2, "name": "Doing" }, "allowed_statuses": [
            { "id": 5, "name": "Closed", "is_closed": true },
            { "id": 2, "name": "Doing" }, { "id": 1, "name": "New" } ] });
        assert_eq!(statuses(&issue), own(&[(5, "Closed"), (1, "New")]));
        let only =
            json!({ "status": { "id": 2 }, "allowed_statuses": [{ "id": 2, "name": "Doing" }] });
        assert_eq!(statuses(&only), own(&[]));
        assert_eq!(statuses(&json!({ "status": { "id": 2 } })), own(&[]));
        assert_eq!(statuses(&json!({ "allowed_statuses": null })), own(&[]));
        for bad in [
            json!([]),
            json!({ "allowed_statuses": [] }),
            json!({ "status": { "id": 0 }, "allowed_statuses": [] }),
            json!({ "status": { "id": 2 }, "allowed_statuses": {} }),
        ] {
            assert_eq!(statuses(&bad), Err(INVALID), "{bad}");
        }
    }

    #[test]
    fn activities_skip_inactive_ones() {
        let all = json!({ "time_entry_activities": [
            { "id": 9, "name": "Design", "is_default": false, "active": true },
            { "id": 8, "name": "Retired", "active": false },
            { "id": 10, "name": "Çözüm" } ] });
        assert_eq!(activities(&all), own(&[(9, "Design"), (10, "Çözüm")]));
        assert_eq!(activities(&json!({})), own(&[]));
        let odd = json!({ "time_entry_activities": [{ "id": 9, "name": "D", "active": "yes" }] });
        assert_eq!(activities(&odd), Err(INVALID));
    }

    #[test]
    fn ids_and_names_must_be_plain() {
        let long = "x".repeat(NAME_CHARS + 1);
        for item in [
            json!({ "id": 0, "name": "A" }),
            json!({ "id": -1, "name": "A" }),
            json!({ "id": 1.5, "name": "A" }),
            json!({ "id": "1", "name": "A" }),
            json!({ "name": "A" }),
            json!({ "id": 1 }),
            json!({ "id": 1, "name": " \u{3000}" }),
            json!({ "id": 1, "name": "A\nB" }),
            json!({ "id": 1, "name": "A\u{1b}[31m" }),
            json!({ "id": 1, "name": "\u{202e}A" }),
            json!({ "id": 1, "name": "A\u{200b}" }),
            json!({ "id": 1, "name": long }),
            json!("A"),
        ] {
            let list = json!({ "time_entry_activities": [item] });
            assert_eq!(activities(&list), Err(INVALID), "{list}");
        }
        let twice = json!({ "time_entry_activities": [
            { "id": 1, "name": "A" }, { "id": 1, "name": "B", "active": false } ] });
        assert_eq!(activities(&twice), Err(DUPLICATE));
        let edge =
            json!({ "time_entry_activities": [{ "id": 1, "name": "x".repeat(NAME_CHARS) }] });
        assert_eq!(activities(&edge).map(|l| l.len()), Ok(1));
    }

    #[test]
    fn members_follow_pages_in_order_and_label_groups() {
        let first = vec![member("user", 4, "Ada"), member("group", 12, "Reviewers")];
        let last = page(3, 2, 2, vec![member("user", 5, "Lin")]);
        let (got, asked) = run(7, vec![page(3, 0, 2, first), last]);
        let want = [(4, "Ada"), (12, "Reviewers (group)"), (5, "Lin")];
        assert_eq!((got, asked), (own(&want), vec![0, 2]));
        assert_eq!(run(7, vec![page(0, 0, 25, vec![])]), (own(&[]), vec![0]));
    }

    #[test]
    fn members_refuse_pages_that_do_not_add_up() {
        let (a, b) = (|| member("user", 4, "Ada"), || member("user", 5, "Lin"));
        let one = |item: Value| vec![page(1, 0, 25, vec![item])];
        let two = |second: Value| vec![page(2, 0, 1, vec![a()]), second];
        let mut other = a();
        other["project"]["id"] = json!(8);
        let mut both = a();
        both["group"] = json!({ "id": 5, "name": "Ops" });
        let cases = [
            (one(other), OTHER_PROJECT),
            (one(json!({ "user": { "id": 4, "name": "Ada" } })), INVALID),
            (one(json!({ "project": { "id": 7 } })), INVALID),
            (one(both), INVALID),
            (one(member("user", 0, "Ada")), INVALID),
            (one(member("group", 4, "Ops\u{202e}")), INVALID),
            (two(page(2, 1, 1, vec![a()])), DUPLICATE),
            (two(page(2, 1, 1, vec![])), CHANGED),
            (two(page(3, 1, 1, vec![b()])), CHANGED),
            (vec![page(1, 0, 25, vec![a(), b()])], CHANGED),
            (vec![page(5001, 0, 25, vec![a()])], TOO_MANY),
            (vec![page(1, 1, 25, vec![a()])], INVALID),
            (vec![page(1, 0, 0, vec![a()])], INVALID),
            (vec![page(2, 0, 1, vec![a(), b()])], INVALID),
            (vec![json!({ "total_count": 0, "offset": 0 })], INVALID),
            (vec![], "no more pages"),
        ];
        for (pages, want) in cases {
            assert_eq!(run(7, pages).0, Err(want));
        }
        assert_eq!(run(0, vec![page(0, 0, 25, vec![])]), (Err(INVALID), vec![]));
    }
}
