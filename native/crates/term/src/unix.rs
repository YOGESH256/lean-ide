//! Who is on a pseudo-terminal, and how they are made to leave.
//!
//! A shell starts programs, and some of them it puts in the background. When the terminal goes
//! away, all of them have to go: nothing that was started in a block may outlive the block.

use alacritty_terminal::tty::Pty;
use rustix::process::{Pid, Signal, kill_process, kill_process_group};
use std::fs::File;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How long programs get to leave after they were told the terminal is going away, before they
/// are forced. A shell needs a moment for this: it writes down its history first.
const LEAVE_TIME: Duration = Duration::from_millis(400);
/// How often it is looked whether they have left.
const LOOK_EVERY: Duration = Duration::from_millis(15);

/// Our side of a pseudo-terminal.
pub(crate) struct Tty {
    /// Kept open for as long as the terminal lives. Besides answering questions, this keeps
    /// the name below ours: the system gives a name to someone else only once every hold on
    /// the pseudo-terminal is gone.
    master: File,
    /// The terminal's name on this system, such as `/dev/ttys004`.
    name: String,
    /// The shell. It leads a session of its own, so its number is also that of its group.
    shell: Pid,
}

impl Tty {
    pub(crate) fn of(pty: &Pty) -> std::io::Result<Tty> {
        let master = pty.file().try_clone()?;
        let name = rustix::pty::ptsname(&master, Vec::new())?.to_string_lossy().into_owned();
        Ok(Tty { master, name, shell: Pid::from_child(pty.child()) })
    }

    /// Whether the shell itself is in front: it waits at its prompt. While it runs a program
    /// and waits for it, that program's group is in front instead.
    pub(crate) fn shell_is_in_front(&self) -> bool {
        // When it cannot be told, nothing is claimed to be running.
        rustix::termios::tcgetpgrp(&self.master).map_or(true, |front| front == self.shell)
    }

    /// What the shell has started and what is still on this terminal: the program in front and
    /// those in the background. Empty when it cannot be told.
    ///
    /// The system lists the programs of a terminal by the terminal's name. It does so only
    /// while the shell lives: once the shell has ended, its programs belong to no terminal.
    fn started_by_the_shell(&self) -> Vec<Pid> {
        if !names_a_terminal(&self.name) {
            return Vec::new();
        }
        let listed = Command::new("ps").args(["-o", "pid=,stat=", "-t", &self.name]).stdin(Stdio::null()).stderr(Stdio::null()).output();
        let Ok(listed) = listed else { return Vec::new() };
        String::from_utf8_lossy(&listed.stdout).lines().filter_map(|line| running_pid(line)).filter(|pid| *pid != self.shell).collect()
    }

    /// Makes everything on the terminal leave. Everyone is first told that the terminal is
    /// going away, the way closing a terminal window tells them: an editor then keeps what was
    /// typed, a shell saves its history. Whoever is still there a moment later is ended by
    /// force.
    ///
    /// The shell goes last. While it lives, the system can say what it started; a program that
    /// does not listen would otherwise be left behind where nobody finds it.
    ///
    /// `shell_has_ended` is asked again and again: the shell's end is noticed on another thread.
    pub(crate) fn clear(&self, shell_has_ended: impl Fn() -> bool) {
        send_away(|| if shell_has_ended() { Vec::new() } else { self.started_by_the_shell() }, kill_process);
        // The shell's group, not the shell alone: a shell that was only given a script to
        // run keeps what it starts in its own group.
        send_away(|| if shell_has_ended() { Vec::new() } else { vec![self.shell] }, kill_process_group);
    }
}

/// Whether `name` can be handed to the system's list as the name of one terminal. What the
/// list answers decides who is told to leave, so a name that could be read as anything else
/// ("no terminal", "any terminal") is never asked about.
fn names_a_terminal(name: &str) -> bool {
    name.strip_prefix("/dev/").is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '/'))
}

/// The process a line of the system's list names, unless it has ended already and only waits to
/// be taken off the list (state Z).
fn running_pid(line: &str) -> Option<Pid> {
    let mut words = line.split_whitespace();
    let pid = words.next()?.parse::<i32>().ok().filter(|pid| *pid > 1)?;
    let state = words.next()?;
    if state.starts_with('Z') { None } else { Pid::from_raw(pid) }
}

/// Tells those that `who` names to leave, and forces whoever `who` still names a moment later.
/// `who` is asked anew each time, so nobody is forced who was not just seen to be there.
fn send_away(who: impl Fn() -> Vec<Pid>, tell: impl Fn(Pid, Signal) -> rustix::io::Result<()>) {
    let there = who();
    if there.is_empty() {
        return;
    }
    for pid in there {
        // "The terminal is gone." A program that was put to sleep (Ctrl+Z) hears nothing
        // until it is woken, so it is woken.
        let _ = tell(pid, Signal::HUP);
        let _ = tell(pid, Signal::CONT);
    }
    let until = Instant::now() + LEAVE_TIME;
    loop {
        std::thread::sleep(LOOK_EVERY);
        let left = who();
        if left.is_empty() {
            return;
        }
        if Instant::now() >= until {
            for pid in left {
                let _ = tell(pid, Signal::KILL);
            }
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn pid(raw: i32) -> Pid {
        Pid::from_raw(raw).unwrap()
    }

    #[test]
    fn a_line_of_the_systems_list_names_a_process_that_still_runs() {
        assert_eq!(running_pid("82117 Ss+ "), Some(pid(82117)));
        assert_eq!(running_pid("  412 S"), Some(pid(412)));
        // Ended already, and only waiting to be taken off the list.
        assert_eq!(running_pid("  413 Z"), None);
        assert_eq!(running_pid("  413 Z+"), None);
        // Never "everyone" or the system's first process, whatever the list says.
        assert_eq!(running_pid("1 Ss"), None);
        assert_eq!(running_pid("0 Ss"), None);
        assert_eq!(running_pid("-5 Ss"), None);
        assert_eq!(running_pid(""), None);
        assert_eq!(running_pid("PID STAT"), None);
    }

    #[test]
    fn only_the_name_of_one_terminal_is_asked_about() {
        // As the Mac names them, and as Linux does.
        assert!(names_a_terminal("/dev/ttys004"));
        assert!(names_a_terminal("/dev/pts/12"));
        // Nothing that the list could take for "every terminal" or "no terminal".
        for name in ["", "-", "?", "/dev/", "ttys004", "/dev/tty s004", "/dev/pts/1,/dev/pts/2", "/dev/-"] {
            assert!(!names_a_terminal(name), "{name:?}");
        }
    }

    #[test]
    fn whoever_leaves_when_told_is_not_forced() {
        let told = RefCell::new(Vec::new());
        // There at first, gone at the next look.
        let looks = RefCell::new(0);
        let who = || {
            *looks.borrow_mut() += 1;
            if *looks.borrow() == 1 { vec![pid(500), pid(501)] } else { Vec::new() }
        };
        send_away(who, |pid, signal| {
            told.borrow_mut().push((pid.as_raw_nonzero().get(), signal));
            Ok(())
        });
        assert_eq!(*told.borrow(), [(500, Signal::HUP), (500, Signal::CONT), (501, Signal::HUP), (501, Signal::CONT)]);
    }

    #[test]
    fn whoever_stays_is_forced_after_a_moment_and_nobody_else() {
        let told = RefCell::new(Vec::new());
        let began = Instant::now();
        // 500 leaves when told; 501 stays whatever it is told.
        let looks = RefCell::new(0);
        let who = || {
            *looks.borrow_mut() += 1;
            if *looks.borrow() == 1 { vec![pid(500), pid(501)] } else { vec![pid(501)] }
        };
        send_away(who, |pid, signal| {
            told.borrow_mut().push((pid.as_raw_nonzero().get(), signal));
            Ok(())
        });
        assert!(began.elapsed() >= LEAVE_TIME);
        assert_eq!(told.borrow().last(), Some(&(501, Signal::KILL)));
        assert_eq!(told.borrow().iter().filter(|(_, signal)| *signal == Signal::KILL).count(), 1);
    }

    #[test]
    fn nobody_there_means_nothing_is_done() {
        let began = Instant::now();
        send_away(Vec::new, |_, _| panic!("nobody was there to be told anything"));
        assert!(began.elapsed() < LEAVE_TIME);
    }
}
