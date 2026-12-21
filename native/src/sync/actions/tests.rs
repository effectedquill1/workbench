use super::*;

fn responses() -> (Value, Value) {
    let account = json!({"user":{"id":5,"login":"demo"}});
    let issue = json!({
        "id":42, "project":{"id":7,"name":"Demo"}, "subject":"Example",
        "status":{"id":1,"name":"Open"}, "updated_on":"2026-12-01T00:00:00Z",
        "allowed_statuses":[{"id":1,"name":"Open"},{"id":8,"name":"Resolved"}]
    });
    (account, issue)
}

fn issue() -> Issue {
    let (account, data) = responses();
    Issue {
        summary: PathBuf::from("Generated/Redmine/7/42.md"),
        settings: Settings::default(),
        live: Live::parse(42, 7, &account, &data).unwrap(),
        statuses: options::statuses(&data),
    }
}

#[test]
fn live_requires_the_saved_target_and_identifiable_account() {
    let (account, mut data) = responses();
    assert!(Live::parse(43, 7, &account, &data).is_err());
    assert!(Live::parse(42, 8, &account, &data).is_err());
    assert!(Live::parse(42, 7, &Value::Null, &data).is_err());
    for (key, value) in [
        ("updated_on", Value::Null),
        ("assigned_to", json!({"name":"Ada"})),
        ("status", json!({"id":0,"name":"Open"})),
        ("subject", json!("Untrusted\nTitle")),
    ] {
        let original = data[key].take();
        data[key] = value;
        assert!(Live::parse(42, 7, &account, &data).is_err());
        data[key] = original;
    }
}

#[test]
fn comment_previews_only_the_submitted_text() {
    let form = issue().form(Kind::Comment).unwrap();
    assert!(form.review(0, "  ", "", "").is_err());
    let r = form
        .review(0, "  Ready\n\"test\"  ", "1.5", "2026-10-01")
        .unwrap();
    assert!(matches!(r.destination, Destination::Issue(42)));
    assert_eq!(r.detail(), "Ready\n\"test\"");
    assert_eq!(r.body, json!({"issue":{"notes":r.detail()}}));
    assert_eq!(r.verify(&form.issue.live, &[]), Ok(()));
}

#[test]
fn status_and_assignment_require_a_listed_choice_and_change_only_one_field() {
    let status = issue().form(Kind::Status).unwrap();
    let assign = Form {
        issue: issue(),
        kind: Kind::Assign,
        choices: vec![(11, "Lin".into()), (77, "Ada".into())],
    };
    for form in [&status, &assign] {
        for index in [0, 3, u32::MAX] {
            assert!(form.review(index, "", "", "").is_err());
        }
    }
    let s = status.review(1, "ignored", "", "").unwrap();
    assert!(matches!(s.destination, Destination::Issue(42)));
    assert_eq!(s.body, json!({"issue":{"status_id":8}}));
    assert!(s.detail().starts_with("Open") && s.detail().contains("Resolved"));
    let a = assign.review(2, "ignored", "", "").unwrap();
    assert!(matches!(a.destination, Destination::Issue(42)));
    assert_eq!(a.body, json!({"issue":{"assigned_to_id":77}}));
    assert!(a.detail().starts_with("Unassigned") && a.detail().contains("Ada"));
}

#[test]
fn time_requires_activity_duration_and_date_with_optional_description() {
    let form = Form {
        issue: issue(),
        kind: Kind::Time,
        choices: vec![(9, "Design".into())],
    };
    let day = "2026-10-01";
    assert!(form.review(0, "", "1:30", day).is_err());
    assert!(form.review(1, "", "1:60", day).is_err());
    assert!(form.review(1, "", "1:30", "2026-02-29").is_err());
    let r = form.review(1, "  Review  ", "1:30", day).unwrap();
    assert!(matches!(r.destination, Destination::Time));
    let mut body = json!({"time_entry":{
        "issue_id":42, "hours":1.5, "activity_id":9, "spent_on":day, "comments":"Review"
    }});
    assert_eq!(r.body, body);
    for text in ["Design", "1:30", day, "Review"] {
        assert!(r.detail().contains(text));
    }
    body["time_entry"]
        .as_object_mut()
        .unwrap()
        .remove("comments");
    assert_eq!(form.review(1, "", "1,5", day).unwrap().body, body);
}

#[test]
fn review_expires_on_account_issue_or_selected_option_changes() {
    let form = issue().form(Kind::Status).unwrap();
    let r = form.review(1, "", "", "").unwrap();
    let live = &form.issue.live;
    assert_eq!(r.verify(live, &form.choices), Ok(()));
    assert_eq!(r.verify(live, &[]), Err(CHANGED));
    assert_eq!(r.verify(live, &[(8, "Closed".into())]), Err(CHANGED));
    assert_eq!(r.verify(live, &[(9, "Resolved".into())]), Err(CHANGED));
    for mutate in [
        |v: &mut Live| v.actor.0 += 1,
        |v: &mut Live| v.subject.push('!'),
        |v: &mut Live| v.updated = "2026-12-02T00:00:00Z".into(),
        |v: &mut Live| v.status.0 += 1,
        |v: &mut Live| v.assignee = Some((11, "Lin".into())),
    ] {
        let mut stale = live.clone();
        mutate(&mut stale);
        assert_eq!(r.verify(&stale, &form.choices), Err(CHANGED));
    }
}
