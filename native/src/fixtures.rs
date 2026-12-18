pub struct Issue {
    pub id: u32,
    pub title: &'static str,
    pub project: &'static str,
    pub repo: &'static str,
    pub file: &'static str,
    pub hint: &'static str,
    pub test: &'static str,
    pub draft: &'static str,
    pub agent: usize,
    pub status: &'static str,
}

pub const ISSUES: [Issue; 6] = [
    Issue {
        id: 1842,
        title: "Fix the sign-in redirect",
        project: "Campus Portal",
        repo: "campus-portal",
        file: "auth/redirect.py",
        hint: "Keep the destination when a student signs in from an email link.",
        test: "Check an expired session",
        draft: "Only accept return paths on this site.",
        agent: 0,
        status: "Working",
    },
    Issue {
        id: 1857,
        title: "Translate the profile menu",
        project: "Campus Portal",
        repo: "campus-portal",
        file: "views/profile.xml",
        hint: "Use the selected language for all profile actions.",
        test: "Verify ğ, ş, ı and İ in Turkish",
        draft: "Check the search behavior of dotted and dotless i.",
        agent: 1,
        status: "Needs you",
    },
    Issue {
        id: 1861,
        title: "Keep the course filters",
        project: "Campus Portal",
        repo: "campus-portal",
        file: "courses/filters.py",
        hint: "Preserve the semester while switching departments.",
        test: "Test empty results",
        draft: "Keep the filtered URL shareable.",
        agent: 2,
        status: "Idle",
    },
    Issue {
        id: 2104,
        title: "Correct the stock export",
        project: "Inventory",
        repo: "inventory",
        file: "export/stock.py",
        hint: "Match the CSV quantities with the selected warehouse.",
        test: "Test fractional quantities",
        draft: "Keep the regional decimal format.",
        agent: 1,
        status: "Working",
    },
    Issue {
        id: 2110,
        title: "Add a barcode shortcut",
        project: "Inventory",
        repo: "inventory",
        file: "ui/scanner.js",
        hint: "Return to scanning from the results page.",
        test: "Try two scans in a row",
        draft: "Avoid stealing focus from text fields.",
        agent: 0,
        status: "Needs you",
    },
    Issue {
        id: 902,
        title: "Group tickets by team",
        project: "Service Desk",
        repo: "service-desk",
        file: "views/queue.xml",
        hint: "Separate assigned and unassigned tickets.",
        test: "Test an empty queue",
        draft: "Preserve the original ticket order.",
        agent: 2,
        status: "Idle",
    },
];

impl Issue {
    pub fn matches(&self, text: &str) -> bool {
        let key = format!(
            "{} #{} {} {}",
            self.project, self.id, self.title, self.status
        )
        .to_lowercase();
        text.split_whitespace()
            .all(|q| key.contains(&q.to_lowercase()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filters() {
        assert!(ISSUES[0].matches("  #1842  portal Redir"));
        assert!(!ISSUES[0].matches("Inventory #1842"));
        assert!(ISSUES.iter().all(|t| t.matches("")));
        assert_eq!(ISSUES.iter().filter(|t| t.matches("NeEds you")).count(), 2);
        assert!(ISSUES.iter().all(|t| !t.matches("unfindable")));
    }
}
