use serde_json::{Map, Value, json};
use std::collections::HashSet;

const PAGE_LIMIT: usize = 100;
const MAX_ITEMS: usize = 50_000;

/// Fetches all Redmine projects with minimal `{id, name}` fields.
pub fn projects(
    get: &mut impl FnMut(&str) -> Result<Value, &'static str>,
) -> Result<Vec<Value>, &'static str> {
    let base = format!("/projects.json?limit={PAGE_LIMIT}&offset=");
    paginate(get, "projects", &base, |v| {
        let o = v.as_object().ok_or("project must be object")?;
        let (id, name) = (req_id(o, "id")?, req_str(o, "name")?);
        Ok((id, json!({ "id": id, "name": name })))
    })
}

/// Fetches all issues for one Redmine project (excluding subprojects).
pub fn issues(
    get: &mut impl FnMut(&str) -> Result<Value, &'static str>,
    project: u64,
    since: Option<&str>,
) -> Result<Vec<Value>, &'static str> {
    if project == 0 {
        return Err("invalid project id");
    }
    let flt = since.map(encode_since).transpose()?.unwrap_or_default();
    let base = format!(
        "/issues.json?project_id={project}&subproject_id=%21%2A&status_id=%2A&sort=id:asc{flt}&limit={PAGE_LIMIT}&offset="
    );
    paginate(get, "issues", &base, |v| project_issue(v, project))
}

fn paginate(
    get: &mut impl FnMut(&str) -> Result<Value, &'static str>,
    key: &str,
    base: &str,
    mut map_item: impl FnMut(&Value) -> Result<(u64, Value), &'static str>,
) -> Result<Vec<Value>, &'static str> {
    let (mut out, mut seen, mut offset) = (Vec::new(), HashSet::new(), 0usize);
    let mut count = None;
    loop {
        let body = get(&format!("{base}{offset}"))?;
        let o = body.as_object().ok_or("response must be object")?;
        let total = req_usize(o, "total_count")?;
        let off = req_usize(o, "offset")?;
        let lim = req_usize(o, "limit")?;
        let items = o
            .get(key)
            .and_then(Value::as_array)
            .ok_or("missing array")?;
        if total > MAX_ITEMS {
            return Err("collection exceeds 50000 item cap");
        }
        if off != offset || lim == 0 || items.len() > lim {
            return Err("invalid pagination metadata");
        }
        if *count.get_or_insert(total) != total || offset + items.len() > total {
            return Err("Collection changed during pagination. Refresh the preview.");
        }
        if items.is_empty() && offset != total {
            return Err("Incomplete Redmine collection. Refresh the preview.");
        }
        for item in items {
            let (id, clean) = map_item(item)?;
            if !seen.insert(id) {
                return Err("Duplicate result during pagination. Refresh the preview.");
            }
            out.push(clean);
        }
        offset = offset.checked_add(items.len()).ok_or("offset overflow")?;
        if offset >= total {
            return Ok(out);
        }
    }
}

fn project_issue(item: &Value, expected: u64) -> Result<(u64, Value), &'static str> {
    let o = item.as_object().ok_or("issue must be object")?;
    let id = req_id(o, "id")?;
    let (p, st) = (req_obj(o, "project")?, req_obj(o, "status")?);
    let pid = req_id(p, "id")?;
    if pid != expected {
        return Err("issue project out of scope");
    }
    let mut out = json!({
        "id": id, "project": { "id": pid, "name": req_str(p, "name")? },
        "subject": req_str(o, "subject")?, "status": { "name": req_str(st, "name")? },
        "updated_on": req_str(o, "updated_on")?,
    });
    let m = out.as_object_mut().expect("json! object");
    if let Some(v) = o.get("assigned_to").filter(|v| !v.is_null()) {
        let a = v.as_object().ok_or("malformed assigned_to")?;
        m.insert("assigned_to".into(), json!({ "name": req_str(a, "name")? }));
    }
    if let Some(v) = o.get("due_date") {
        if !v.is_null() {
            req_str(o, "due_date")?;
        }
        m.insert("due_date".into(), v.clone());
    }
    Ok((id, out))
}

fn req_obj<'a>(o: &'a Map<String, Value>, k: &str) -> Result<&'a Map<String, Value>, &'static str> {
    o.get(k).and_then(Value::as_object).ok_or("missing object")
}

fn req_id(o: &Map<String, Value>, k: &str) -> Result<u64, &'static str> {
    let n = o.get(k).and_then(Value::as_u64).ok_or("invalid id")?;
    (n > 0).then_some(n).ok_or("invalid id")
}

fn req_str<'a>(o: &'a Map<String, Value>, k: &str) -> Result<&'a str, &'static str> {
    match o.get(k).and_then(Value::as_str) {
        Some(s) if !s.is_empty() && s.len() <= 4096 && !s.contains('\0') => Ok(s),
        _ => Err("invalid string"),
    }
}

fn req_usize(o: &Map<String, Value>, k: &str) -> Result<usize, &'static str> {
    let n = o.get(k).and_then(Value::as_u64).ok_or("invalid metadata")?;
    usize::try_from(n).map_err(|_| "metadata out of range")
}

fn encode_since(ts: &str) -> Result<String, &'static str> {
    let m = |b: &[u8], pat: &[u8]| {
        b.len() == pat.len()
            && b.iter()
                .zip(pat)
                .all(|(&c, &k)| (k == b'#' && c.is_ascii_digit()) || c == k)
    };
    let b = ts.as_bytes();
    let mut ok = b.len() >= 10 && m(&b[..10], b"####-##-##");
    if ok && b.len() > 10 {
        let r = &b[10..];
        ok = r.len() >= 10 && m(&r[..9], b"T##:##:##");
        if ok {
            let mut t = &r[9..];
            if let Some(f) = t.strip_prefix(b".") {
                let n = f.iter().take_while(|c| c.is_ascii_digit()).count();
                ok = (1..=9).contains(&n);
                t = &f[n..];
            }
            ok &= t == b"Z" || (matches!(t.first(), Some(b'+' | b'-')) && m(&t[1..], b"##:##"));
        }
    }
    if !ok {
        return Err("invalid since timestamp");
    }
    let enc = ts.replace(':', "%3A").replace('+', "%2B");
    Ok(format!("&updated_on=%3E%3D{enc}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    fn pg(k: &str, items: Vec<Value>, tot: usize, off: usize, lim: usize) -> Value {
        json!({ k: items, "total_count": tot, "offset": off, "limit": lim })
    }

    fn iss(id: u64, proj: u64) -> Value {
        json!({
            "id": id, "project": {"id": proj, "name": "Campus", "identifier": "c"},
            "subject": format!("Issue {id}"), "description": "drop", "custom_fields": [1],
            "status": {"id": 1, "name": "Open"}, "assigned_to": {"id": 9, "name": "Ada"},
            "due_date": "2026-05-01", "updated_on": "2026-04-18T10:00:00Z"
        })
    }

    fn pop(u: &str, v: &mut Vec<String>, q: &mut VecDeque<Value>) -> Result<Value, &'static str> {
        v.push(u.to_owned());
        Ok(q.pop_front().unwrap())
    }

    #[test]
    fn pagination_and_projection() {
        let p = |id, n| json!({"id": id, "name": n, "description": "x"});
        let mut q = VecDeque::from([
            pg("projects", vec![p(1, "A"), p(2, "B")], 3, 0, 2),
            pg("projects", vec![p(3, "C")], 3, 2, 2),
        ]);
        let mut urls = Vec::new();
        let rows = projects(&mut |u| pop(u, &mut urls, &mut q)).unwrap();
        assert_eq!(urls[0], "/projects.json?limit=100&offset=0");
        assert_eq!(urls[1], "/projects.json?limit=100&offset=2");
        assert!(rows.len() == 3 && rows[0] == json!({"id": 1, "name": "A"}));
        assert_eq!(rows[1], json!({"id": 2, "name": "B"}));

        let mut i2 = iss(11, 7);
        (i2["assigned_to"], i2["due_date"]) = (Value::Null, Value::Null);
        q = VecDeque::from([
            pg("issues", vec![iss(10, 7)], 2, 0, 100),
            pg("issues", vec![i2], 2, 1, 100),
        ]);
        urls.clear();
        let ts = Some("2026-04-18T09:30:00+03:00");
        let rows = issues(&mut |u| pop(u, &mut urls, &mut q), 7, ts).unwrap();
        let want = "/issues.json?project_id=7&subproject_id=%21%2A&status_id=%2A&sort=id:asc&updated_on=%3E%3D2026-04-18T09%3A30%3A00%2B03%3A00&limit=100&offset=0";
        assert_eq!(urls[0], want);
        assert!(rows.len() == 2 && rows[0].get("description").is_none());
        assert_eq!(rows[0]["assigned_to"], json!({"name": "Ada"}));
        assert!(rows[1].get("assigned_to").is_none());
        assert_eq!(rows[1].get("due_date"), Some(&Value::Null));
    }

    #[test]
    fn moving_results_cannot_publish_a_partial_page() {
        for (second, total) in [(1, 2), (2, 3), (2, 1)] {
            let mut q = VecDeque::from([
                pg("issues", vec![iss(1, 7)], 2, 0, 1),
                pg("issues", vec![iss(second, 7)], total, 1, 1),
            ]);
            assert!(issues(&mut |_| q.pop_front().ok_or("unexpected request"), 7, None).is_err());
        }
    }

    #[test]
    fn empty_and_errors() {
        let mut empty = |_: &str| Ok(pg("issues", vec![], 0, 0, 100));
        assert!(issues(&mut empty, 7, None).unwrap().is_empty());
        assert!(issues(&mut empty, 0, None).is_err());
        assert!(issues(&mut empty, 7, Some("2026-04-18&x=1")).is_err());
        let (mut ba, mut bd) = (iss(1, 7), iss(1, 7));
        (ba["assigned_to"], bd["due_date"]) = (json!("x"), json!(123));
        for (items, tot, off, lim) in [
            (vec![], 50_001, 0, 100),
            (vec![], 5, 0, 100),
            (vec![iss(1, 7)], 1, 1, 100),
            (vec![iss(1, 7)], 1, 0, 0),
            (vec![iss(1, 7), iss(2, 7)], 2, 0, 1),
            (vec![iss(1, 99)], 1, 0, 100),
            (vec![ba], 1, 0, 100),
            (vec![bd], 1, 0, 100),
        ] {
            let mut g = |_: &str| Ok(pg("issues", items.clone(), tot, off, lim));
            assert!(issues(&mut g, 7, None).is_err());
        }
        let mut q = VecDeque::from([Ok(pg("issues", vec![iss(1, 7)], 2, 0, 1)), Err("boom")]);
        let mut g = |_: &str| q.pop_front().unwrap();
        assert_eq!(issues(&mut g, 7, None), Err("boom"));
    }
}
