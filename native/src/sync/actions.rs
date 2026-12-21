//! Manual changes are scoped to one saved summary and one signed-in account.
//! Opening, choosing and reviewing are read-only. Only Review::confirm sends.
mod fields;
mod options;
#[cfg(test)]
mod tests;

use super::{
    Result, Settings, catalog,
    client::{Client, Destination, Lookup},
};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const INVALID: &str = "Redmine returned incomplete or invalid issue or account information.";
const CHANGED: &str =
    "The issue, account or available choices changed. Reopen the issue and review again.";
const UNLINKED: &str = "Open a summary from the current Redmine import.";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Comment,
    Status,
    Assign,
    Time,
}

type Named = (u64, String);

#[derive(Clone, PartialEq, Eq)]
struct Live {
    actor: Named,
    project: Named,
    id: u64,
    subject: String,
    status: Named,
    assignee: Option<Named>,
    updated: String,
}

fn text(v: &Value) -> Result<String> {
    v.as_str()
        .filter(|s| options::visible(s))
        .map(str::to_owned)
        .ok_or(INVALID)
}

fn named(v: &Value, field: &str) -> Result<Named> {
    let id = v["id"].as_u64().filter(|n| *n > 0).ok_or(INVALID)?;
    Ok((id, text(&v[field])?))
}

fn display((id, name): &Named) -> String {
    format!("{name}  ·  #{id}")
}

pub(super) fn account_label(response: &Value) -> Result<String> {
    Ok(display(&named(&response["user"], "login")?))
}

impl Live {
    fn parse(id: u64, project: u64, account: &Value, issue: &Value) -> Result<Self> {
        if id == 0 || issue["id"] != id || issue["project"]["id"] != project {
            return Err(CHANGED);
        }
        let assignee = match issue.get("assigned_to") {
            None | Some(Value::Null) => None,
            Some(v) => Some(named(v, "name")?),
        };
        Ok(Self {
            actor: named(&account["user"], "login")?,
            project: named(&issue["project"], "name")?,
            id,
            subject: text(&issue["subject"])?,
            status: named(&issue["status"], "name")?,
            assignee,
            updated: text(&issue["updated_on"])?,
        })
    }
}

#[derive(Clone)]
pub struct Issue {
    summary: PathBuf,
    settings: Settings,
    live: Live,
    statuses: options::Choices,
}

// A note's title, frontmatter and contents have no say over a write's target.
fn local(summary: &Path) -> Result<(Settings, u64, u64)> {
    catalog::saved(|s, snapshot| {
        let data = catalog::read(s, snapshot)?;
        let row = data
            .issues
            .iter()
            .find(|r| r.path == summary)
            .ok_or(UNLINKED)?;
        Ok((s.clone(), row.id, row.project))
    })
}

// Bound the whole preflight, including membership pagination. Each curl
// transfer also has its own timeout. An expired review cannot be sent.
struct Checks {
    client: Client,
    started: Instant,
}

impl Checks {
    fn timely(&self) -> Result<()> {
        if self.started.elapsed() >= Duration::from_secs(45) {
            return Err("Checking Redmine took too long. Reopen the issue.");
        }
        Ok(())
    }

    fn lookup(&self, route: Lookup) -> Result<Value> {
        self.timely()?;
        let value = self.client.lookup(route)?;
        self.timely()?;
        Ok(value)
    }
}

pub fn open(summary: PathBuf) -> Result<Issue> {
    let (settings, id, project) = local(&summary)?;
    let client = settings.client()?;
    let account = client.lookup(Lookup::Account)?;
    let response = client.lookup(Lookup::Issue(id))?;
    let issue = &response["issue"];
    Ok(Issue {
        summary,
        settings,
        live: Live::parse(id, project, &account, issue)?,
        statuses: options::statuses(issue),
    })
}

impl Issue {
    pub fn server(&self) -> &str {
        &self.settings.url
    }

    pub fn account(&self) -> String {
        display(&self.live.actor)
    }

    pub fn title(&self) -> String {
        format!("#{}  {}", self.live.id, self.live.subject)
    }

    pub fn project(&self) -> &str {
        &self.live.project.1
    }

    pub fn status(&self) -> &str {
        &self.live.status.1
    }

    pub fn assignee(&self) -> &str {
        self.live.assignee.as_ref().map_or("Unassigned", |a| &a.1)
    }

    fn check_local(&self) -> Result<()> {
        let (settings, id, project) = local(&self.summary)?;
        if settings != self.settings || id != self.live.id || project != self.live.project.0 {
            return Err("Your Redmine settings or saved issue changed. Reopen the issue.");
        }
        Ok(())
    }

    fn checks(&self) -> Result<Checks> {
        self.check_local()?;
        Ok(Checks {
            client: self.settings.client()?,
            started: Instant::now(),
        })
    }

    fn remote_choices(&self, client: &Checks, kind: Kind) -> options::Choices {
        match kind {
            Kind::Assign => {
                let project = self.live.project.0;
                let mut choices = options::members(project, |offset| {
                    client.lookup(Lookup::Members(project, offset))
                })?;
                choices.retain(|(id, _)| self.live.assignee.as_ref().is_none_or(|a| a.0 != *id));
                Ok(choices)
            }
            Kind::Time => options::activities(&client.lookup(Lookup::Activities)?),
            _ => unreachable!(),
        }
    }

    pub fn form(&self, kind: Kind) -> Result<Form> {
        let choices = match kind {
            Kind::Comment => vec![],
            Kind::Status => self.statuses.clone()?,
            _ => self.remote_choices(&self.checks()?, kind)?,
        };
        if choices.is_empty() {
            match kind {
                Kind::Comment => (),
                Kind::Status => {
                    return Err("Redmine listed no available status changes for this issue.");
                }
                Kind::Assign => return Err("Redmine listed no other members for this project."),
                Kind::Time => return Err("Redmine listed no active time entry activities."),
            }
        }
        Ok(Form {
            issue: self.clone(),
            kind,
            choices,
        })
    }
}

pub struct Form {
    issue: Issue,
    kind: Kind,
    choices: Vec<Named>,
}

impl Form {
    pub fn labels(&self) -> Vec<String> {
        self.choices.iter().map(display).collect()
    }

    /// The picker reserves position zero for its prompt.
    pub fn review(&self, position: u32, message: &str, hours: &str, date: &str) -> Result<Review> {
        let live = &self.issue.live;
        let mut destination = Destination::Issue(live.id);
        let select = || {
            position
                .checked_sub(1)
                .and_then(|p| self.choices.get(p as usize))
                .cloned()
                .ok_or("Select an option first.")
        };
        let (selection, detail, body) = match self.kind {
            Kind::Comment => {
                let comment = fields::message(message, false)?;
                (None, comment.clone(), json!({"issue":{"notes":comment}}))
            }
            Kind::Status => {
                let choice = select()?;
                let detail = format!("{}\n→  {}", display(&live.status), display(&choice));
                let body = json!({"issue":{"status_id":choice.0}});
                (Some(choice), detail, body)
            }
            Kind::Assign => {
                let choice = select()?;
                let old = live
                    .assignee
                    .as_ref()
                    .map(display)
                    .unwrap_or_else(|| "Unassigned".into());
                let detail = format!("{old}\n→  {}", display(&choice));
                let body = json!({"issue":{"assigned_to_id":choice.0}});
                (Some(choice), detail, body)
            }
            Kind::Time => {
                let choice = select()?;
                destination = Destination::Time;
                let amount = fields::hours(hours)?;
                let day = fields::date(date)?;
                let comment = fields::message(message, true)?;
                let mut detail = format!(
                    "{}  ·  {day}\n{}",
                    if hours.contains(':') {
                        format!("{} (h:mm)", hours.trim())
                    } else {
                        format!("{amount} h")
                    },
                    display(&choice)
                );
                let mut entry = json!({"issue_id":live.id, "activity_id":choice.0, "spent_on":day, "hours":amount});
                if !comment.is_empty() {
                    detail.push_str(&format!("\n\n{comment}"));
                    entry["comments"] = Value::String(comment);
                }
                (Some(choice), detail, json!({"time_entry":entry}))
            }
        };
        Ok(Review {
            issue: self.issue.clone(),
            kind: self.kind,
            selection,
            detail,
            destination,
            body,
        })
    }
}

/// A review owns the exact request that was previewed. It cannot be cloned or reused.
pub struct Review {
    issue: Issue,
    kind: Kind,
    selection: Option<Named>,
    detail: String,
    destination: Destination,
    body: Value,
}

impl Review {
    pub fn detail(&self) -> &str {
        &self.detail
    }

    fn verify(&self, current: &Live, choices: &[Named]) -> Result<()> {
        if *current != self.issue.live
            || self
                .selection
                .as_ref()
                .is_some_and(|s| !choices.contains(s))
        {
            return Err(CHANGED);
        }
        Ok(())
    }

    fn recheck(&self) -> Result<Client> {
        // Use the very same key in memory for the final checks and submission.
        let checks = self.issue.checks()?;
        let mut choices = match self.kind {
            Kind::Assign | Kind::Time => self.issue.remote_choices(&checks, self.kind)?,
            _ => vec![],
        };
        let account = checks.lookup(Lookup::Account)?;
        let live = &self.issue.live;
        let response = checks.lookup(Lookup::Issue(live.id))?;
        let issue = &response["issue"];
        if self.kind == Kind::Status {
            choices = options::statuses(issue)?;
        }
        self.verify(
            &Live::parse(live.id, live.project.0, &account, issue)?,
            &choices,
        )?;
        self.issue.check_local()?;
        checks.timely()?;
        Ok(checks.client)
    }

    pub fn confirm(self) -> std::result::Result<String, String> {
        let client = self
            .recheck()
            .map_err(|err| format!("No change sent. {err}"))?;
        let receipt = client
            .deliver(self.destination, &self.body)
            .map_err(str::to_owned)?;
        // A 204 alone cannot tell us whether Redmine applied an editable field.
        let field = match self.kind {
            Kind::Status => "status",
            Kind::Assign => "assigned_to",
            Kind::Comment | Kind::Time => return Ok(receipt),
        };
        let id = self.issue.live.id;
        let matched = client.lookup(Lookup::Issue(id)).is_ok_and(|data| {
            let issue = &data["issue"];
            issue["id"] == id
                && issue["project"]["id"] == self.issue.live.project.0
                && self
                    .selection
                    .as_ref()
                    .is_some_and(|choice| issue[field]["id"] == choice.0)
        });
        if !matched {
            return Err("Redmine accepted the request, but the new value could not be verified. Check the issue before trying again.".into());
        }
        Ok(receipt)
    }
}
