//! Questions, réponses cachées, et texte sans caractères de contrôle.
use std::io::{BufRead, IsTerminal, Write, stdin, stdout};

/// A line without its end, or `None` when the input is over.
pub fn ask(question: &str) -> Option<String> {
    print!("{question}");
    let _ = stdout().flush();
    let mut line = String::new();
    match stdin().lock().read_line(&mut line) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(line.trim_end_matches(['\r', '\n']).to_owned()),
    }
}

/// The same with what is typed kept off the screen.
pub fn ask_secret(question: &str) -> Option<String> {
    if !stdin().is_terminal() {
        return ask(question);
    }
    let hidden = Hidden::start();
    let answer = ask(question);
    drop(hidden);
    println!();
    answer
}

/// Provider names go to a terminal: no escape sequence may come with them.
pub fn clean(text: &str) -> String {
    text.chars().map(|letter| if letter.is_control() { ' ' } else { letter }).collect()
}

/// Leaves time to read a message in a window that closes with the program.
pub fn wait_if_double_clicked() {
    if cfg!(windows) && stdin().is_terminal() && std::env::args().len() == 1 {
        ask("Entrée pour fermer.");
    }
}

/// Typed text is not shown while this lives.
#[cfg(windows)]
struct Hidden(Option<u32>);

#[cfg(windows)]
impl Hidden {
    fn start() -> Self {
        use windows_sys::Win32::System::Console::{
            ENABLE_ECHO_INPUT, GetConsoleMode, GetStdHandle, STD_INPUT_HANDLE, SetConsoleMode,
        };
        // SAFETY: the input handle is the process's own, and the mode an
        // out-pointer to a local.
        unsafe {
            let input = GetStdHandle(STD_INPUT_HANDLE);
            let mut mode = 0;
            if GetConsoleMode(input, &mut mode) == 0 || SetConsoleMode(input, mode & !ENABLE_ECHO_INPUT) == 0 {
                return Self(None);
            }
            Self(Some(mode))
        }
    }
}

#[cfg(windows)]
impl Drop for Hidden {
    fn drop(&mut self) {
        use windows_sys::Win32::System::Console::{GetStdHandle, STD_INPUT_HANDLE, SetConsoleMode};
        if let Some(mode) = self.0 {
            // SAFETY: as above; the mode is the one read before.
            unsafe { SetConsoleMode(GetStdHandle(STD_INPUT_HANDLE), mode) };
        }
    }
}

#[cfg(not(windows))]
struct Hidden;

#[cfg(not(windows))]
impl Hidden {
    fn start() -> Self {
        let _ = std::process::Command::new("stty").arg("-echo").status();
        Self
    }
}

#[cfg(not(windows))]
impl Drop for Hidden {
    fn drop(&mut self) {
        let _ = std::process::Command::new("stty").arg("echo").status();
    }
}
