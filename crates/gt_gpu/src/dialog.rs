//! A desktop dialog for a game that refuses to start (Linux).

use std::process::{Command, Stdio};

/// The dialog programs to try in order, each with its arguments; a critical
/// notification where there is neither.
fn dialog_commands(title: &str, message: &str) -> [(&'static str, Vec<String>); 3] {
    let text = format!("--text={message}");
    [
        ("zenity", args(["--error", "--title", title, &text])),
        // kdialog's `--error` takes the text that follows it, so `--title` goes first.
        ("kdialog", args(["--title", title, "--error", message])),
        ("notify-send", args(["-u", "critical", title, message])),
    ]
}

fn args(args: [&str; 4]) -> Vec<String> {
    args.map(String::from).to_vec()
}

/// Best effort: a game started from a launcher has no terminal to read. The
/// first dialog program that starts is left running (the game quits at once),
/// so a modal dialog never holds the process or freezes the blank window.
pub fn show(title: &str, message: &str) {
    // The tests run the bail path; they must not open windows on the desktop.
    if cfg!(test) {
        return;
    }
    for (program, args) in dialog_commands(title, message) {
        let started = Command::new(program)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        if started.is_ok() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_dialog_program_gets_the_message_where_it_reads_it() {
        let [zenity, kdialog, ..] = &dialog_commands("Title", "boom")[..] else {
            panic!("two dialog programs");
        };
        assert_eq!(zenity.0, "zenity");
        assert_eq!(zenity.1, ["--error", "--title", "Title", "--text=boom"]);
        // `--error` takes the text after it, so a trailing `--title` would be swallowed.
        assert_eq!(kdialog.0, "kdialog");
        assert_eq!(kdialog.1, ["--title", "Title", "--error", "boom"]);
    }

    #[test]
    fn the_dialog_falls_back_to_notify_send() {
        let commands = dialog_commands("Title", "boom");
        let programs: Vec<&str> = commands.iter().map(|(program, _)| *program).collect();
        assert_eq!(programs, ["zenity", "kdialog", "notify-send"]);
        let (_, last) = commands.last().expect("a program");
        assert_eq!(last, &["-u", "critical", "Title", "boom"]);
    }
}
