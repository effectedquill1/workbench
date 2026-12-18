use std::process::Command;

#[cfg(not(target_os = "linux"))]
compile_error!("sandbox requires Linux and /usr/bin/bwrap");

/// Builds a disposable, isolated interactive bash command using bubblewrap.
///
/// The caller assigns a fresh session and controlling PTY before spawning,
/// so `--new-session` is intentionally omitted.
pub fn command() -> Command {
    let mut cmd = Command::new("/usr/bin/bwrap");
    cmd.env_clear();
    cmd.args(["--unshare-all", "--die-with-parent", "--cap-drop", "ALL"]);
    cmd.args(["--hostname", "lab"]);
    for dir in ["/usr/bin", "/usr/lib"] {
        cmd.args(["--ro-bind", dir, dir]);
    }
    for dir in ["/usr/lib64", "/usr/share/terminfo"] {
        cmd.args(["--ro-bind-try", dir, dir]);
    }
    for (target, link) in [
        ("usr/bin", "/bin"),
        ("usr/lib", "/lib"),
        ("usr/lib64", "/lib64"),
    ] {
        cmd.args(["--symlink", target, link]);
    }
    cmd.args(["--proc", "/proc", "--dev", "/dev"]);
    cmd.args(["--tmpfs", "/tmp", "--chdir", "/tmp"]);
    cmd.arg("--clearenv");
    for (key, value) in [
        ("HOME", "/tmp"),
        ("PATH", "/usr/bin:/bin"),
        ("TERM", "xterm-256color"),
        ("LANG", "C.UTF-8"),
        ("PS1", "lab$ "),
        ("HISTFILE", ""),
        ("HISTFILESIZE", "0"),
    ] {
        cmd.args(["--setenv", key, value]);
    }
    cmd.args(["--", "/usr/bin/bash", "--noprofile", "--norc", "-i"]);
    cmd
}

#[cfg(test)]
mod tests {
    use super::command;

    fn args_vec() -> Vec<String> {
        command()
            .get_args()
            .map(|a| a.to_str().expect("UTF-8 arg").to_owned())
            .collect()
    }

    fn has_seq(args: &[String], needle: &[&str]) -> bool {
        args.windows(needle.len())
            .any(|w| w.iter().map(String::as_str).eq(needle.iter().copied()))
    }

    #[test]
    fn boundary_flags_and_clean_env() {
        let cmd = command();
        assert_eq!(cmd.get_program(), "/usr/bin/bwrap");
        assert!(cmd.get_envs().next().is_none());

        let args = args_vec();
        for flag in ["--unshare-all", "--die-with-parent", "--clearenv"] {
            assert!(args.iter().any(|a| a == flag), "missing {flag}");
        }
        for pair in [
            ["--cap-drop", "ALL"],
            ["--proc", "/proc"],
            ["--dev", "/dev"],
            ["--tmpfs", "/tmp"],
            ["--chdir", "/tmp"],
        ] {
            assert!(has_seq(&args, &pair), "missing {pair:?}");
        }
        for forbidden in [
            "--new-session",
            "--share-net",
            "--bind",
            "--bind-try",
            "--dev-bind",
            "--dev-bind-try",
        ] {
            assert!(!args.iter().any(|a| a == forbidden), "found {forbidden}");
        }
        let clear = args.iter().position(|a| a == "--clearenv").unwrap();
        for (i, a) in args.iter().enumerate() {
            if a == "--setenv" {
                assert!(clear < i, "--clearenv must precede --setenv");
            }
        }
    }

    #[test]
    fn minimal_mounts_symlinks_and_shell() {
        let args = args_vec();
        for triple in [
            ["--ro-bind", "/usr/bin", "/usr/bin"],
            ["--ro-bind", "/usr/lib", "/usr/lib"],
            ["--ro-bind-try", "/usr/lib64", "/usr/lib64"],
            [
                "--ro-bind-try",
                "/usr/share/terminfo",
                "/usr/share/terminfo",
            ],
            ["--symlink", "usr/bin", "/bin"],
            ["--symlink", "usr/lib", "/lib"],
            ["--symlink", "usr/lib64", "/lib64"],
            ["--setenv", "HOME", "/tmp"],
            ["--setenv", "PATH", "/usr/bin:/bin"],
            ["--setenv", "TERM", "xterm-256color"],
            ["--setenv", "LANG", "C.UTF-8"],
            ["--setenv", "PS1", "lab$ "],
            ["--setenv", "HISTFILE", ""],
            ["--setenv", "HISTFILESIZE", "0"],
        ] {
            assert!(has_seq(&args, &triple), "missing {triple:?}");
        }
        for w in args.windows(3) {
            if w[0] == "--ro-bind" || w[0] == "--ro-bind-try" {
                assert!(w[1].starts_with("/usr/"), "unexpected host bind {}", w[1]);
                for denied in ["/etc", "/home", "/run", "/tmp", "/var", "/root"] {
                    assert!(!w[1].starts_with(denied));
                }
            }
        }
        assert!(args.ends_with(&[
            "--".to_owned(),
            "/usr/bin/bash".to_owned(),
            "--noprofile".to_owned(),
            "--norc".to_owned(),
            "-i".to_owned(),
        ]));
    }
}
